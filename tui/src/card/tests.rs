use super::*;
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::Platform;
use std::sync::mpsc::channel;

const NOW: i64 = 1_796_000_000; // 2026-11-30

fn say(a: &mut App, who: &str, text: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", who, text, 1);
    m.extra.send = None;
    m.uid = Some(if who == "bob" { "42" } else { "7" }.to_string());
    a.channels[0].record(m, 1);
}

fn press(a: &mut App, c: KeyCode) {
    handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
}

fn screen(a: &App) -> Vec<String> {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let b = t.backend().buffer();
    (0..24)
        .map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

fn on_cursor() -> App {
    let mut a = app();
    a.mode = InputMode::Normal;
    a.focus = 0;
    for i in 0..8 {
        say(&mut a, "alice", &format!("alice line {i}"));
        say(&mut a, "bob", &format!("bob line {i}"));
    }
    press(&mut a, KeyCode::Char('v'));
    a
}

#[test]
fn the_answer_becomes_rows_in_the_desktops_order() {
    let v = json!({
        "profile": {"twitch_created_at": "2022-08-30T00:00:00Z", "twitch_broadcaster_type": "affiliate"},
        "followage": {"followedAt": "2026-09-01T00:00:00Z"},
        "corpus": {"messages": 1500, "firstDay": "2026-01-01"},
    });
    let i = parse(&v, NOW);
    let keys: Vec<_> = i.rows.iter().map(|r| r.0).collect();
    assert_eq!(keys, ["age", "type", "ch_follow", "seen"]);
    assert!(i.registered);
    assert_eq!(i.rows[0].1, "4y 3mo");
    assert_eq!(i.rows[2].1, "3mo");
    assert!(i.rows[3].1.starts_with("1.5k"), "{:?}", i.rows[3]);
}

#[test]
fn no_account_and_a_degraded_followage_say_nothing_they_did_not_know() {
    let v = json!({"profile": {"is_anonymous": true}, "followage": {"degraded": true}});
    let i = parse(&v, NOW);
    assert!(!i.registered);
    assert!(i.rows.is_empty(), "{i:?}");
    let no = parse(&json!({"followage": {"followedAt": null}}), NOW);
    assert_eq!(no.rows, [("ch_follow", tr("card.no").to_string())]);
    assert!(parse(&Value::Null, NOW).rows.is_empty());
}

#[test]
fn recent_is_their_last_plain_lines_in_this_tab_oldest_first() {
    let a = on_cursor();
    let r = recent(&a.channels[0], Platform::Twitch, "ALICE");
    assert_eq!(r.len(), RECENT);
    assert_eq!(r.first().unwrap(), "alice line 2");
    assert_eq!(r.last().unwrap(), "alice line 7");
    assert!(recent(&a.channels[0], Platform::Kick, "alice").is_empty());
}

#[test]
fn user_opens_a_card_by_name_and_esc_goes_back_to_the_box() {
    let mut a = on_cursor();
    a.mode = InputMode::Insert;
    let (_tx, rx) = channel();
    open_named_with(&mut a, Platform::Twitch, "@Bob", |p, u, room, uid| {
        assert_eq!(
            (p, u.as_str(), room.as_deref(), uid),
            (Platform::Twitch, "bob", Some("xqc"), Some(42)),
            "a name seen in this tab keeps its own spelling and id"
        );
        rx
    });
    assert_eq!(a.mode, InputMode::Card);
    let s = screen(&a).join("\n");
    assert!(s.contains("bob line 7") && !s.contains("alice line"), "{s}");
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, InputMode::Insert, "back where it came from");
    assert!(a.card.is_none());
    // a stranger no line of ours shows is asked for as typed
    let (_tx, rx) = channel();
    open_named_with(&mut a, Platform::Twitch, "Ghost", |_, u, _, uid| {
        assert_eq!((u.as_str(), uid), ("Ghost", None));
        rx
    });
    assert!(a.card.is_some());
}

#[test]
fn c_opens_the_card_of_the_line_under_the_cursor_and_esc_goes_back_to_the_cursor() {
    let mut a = on_cursor();
    let (tx, rx) = channel();
    open_with(&mut a, |p, u, room, uid| {
        assert_eq!(
            (p, u.as_str(), room.as_deref()),
            (Platform::Twitch, "bob", Some("xqc"))
        );
        assert_eq!(uid, Some(42), "a twitch line carries its twitch id");
        rx
    });
    assert_eq!(a.mode, InputMode::Card);
    let s = screen(&a).join("\n");
    assert!(s.contains("bob") && s.contains("bob line 7"), "{s}");
    assert!(!s.contains("alice line"), "{s}");
    assert!(s.contains(tr("card.looking_up")), "{s}");
    tx.send(Got::Info(Some(parse(
        &json!({"profile": {"twitch_created_at": "2022-08-30T00:00:00Z"}}),
        NOW,
    ))))
    .unwrap();
    tx.send(Got::Pronouns(Some("he/they".into()))).unwrap();
    pump(&mut a);
    let s = screen(&a).join("\n");
    assert!(
        s.contains("4y 3mo") && !s.contains(tr("card.looking_up")),
        "{s}"
    );
    assert!(
        s.lines().next().unwrap().contains("bob") && s.contains("he/they"),
        "{s}"
    );
    press(&mut a, KeyCode::Esc);
    assert_eq!((a.mode, a.card.is_none()), (InputMode::Cursor, true));
}

#[test]
fn a_failed_ask_keeps_the_lines_and_the_c_key_is_wired() {
    let mut a = on_cursor();
    press(&mut a, KeyCode::Char('c')); // the real key path
    assert_eq!(a.mode, InputMode::Card);
    a.card.as_mut().unwrap().load = Load::Failed;
    let s = screen(&a).join("\n");
    assert!(s.contains("bob line 7") && s.contains('—'), "{s}");
}

#[test]
fn pronouns_are_a_few_short_plain_words_or_nothing() {
    let got = |v: Value| pronouns_of(&v, 42).map(|p| p.to_string());
    let ok = |sets: Value| json!({"degraded": false, "pronouns": {"42": sets}});
    assert_eq!(got(ok(json!(["he", "they"]))).as_deref(), Some("he/they"));
    assert_eq!(
        got(ok(json!(["He", "SHE", "they", "it"]))).as_deref(),
        Some("he/she/they"),
        "three at most, lowercased"
    );
    assert_eq!(
        got(ok(json!([
            "he",
            "<b>x</b>",
            "waytoolongword!",
            "",
            7,
            "a b"
        ])))
        .as_deref(),
        Some("he")
    );
    assert_eq!(got(ok(json!(["<b>"]))), None);
    assert_eq!(got(ok(json!([]))), None);
    assert_eq!(
        got(json!({"degraded": false, "pronouns": {}})),
        None,
        "they set none"
    );
    assert_eq!(
        got(json!({"degraded": true, "pronouns": {"42": ["he"]}})),
        None,
        "could not find out is not an answer"
    );
    assert_eq!(
        got(json!({"pronouns": {"42": ["he"]}})),
        None,
        "a missing flag is not trusted"
    );
    assert_eq!(got(Value::Null), None);
    assert_eq!(
        pronouns_url(42),
        "https://heatsync.org/api/pronouns?platform=twitch&ids=42"
    );
}

#[test]
fn only_a_twitch_line_asks_for_pronouns() {
    let mut a = app();
    a.mode = InputMode::Normal;
    a.focus = 0;
    let mut m = crate::sendmark::stand_in(Platform::Kick, "xqc", "kim", "hey", 1);
    m.extra.send = None;
    m.uid = Some("kick_9".to_string());
    a.channels[0].extra.push((Platform::Kick, "xqc".into()));
    a.channels[0].record(m, 1);
    press(&mut a, KeyCode::Char('v'));
    let (_tx, rx) = channel();
    open_with(&mut a, |p, _, _, uid| {
        assert_eq!((p, uid), (Platform::Kick, None));
        rx
    });
    assert_eq!(a.mode, InputMode::Card);
}

#[test]
fn a_card_in_the_demo_answers_by_itself_without_the_network() {
    let mut a = on_cursor();
    press(&mut a, KeyCode::Char('c'));
    pump(&mut a);
    let c = a.card.as_ref().unwrap();
    assert!(
        matches!(c.load, Load::Got(_)),
        "the demo's card is answered at once"
    );
    assert_eq!(c.pronouns.as_deref(), Some("they/them"));
}

#[test]
fn the_last_days_of_a_year_never_read_as_twelve_months() {
    let day = 86_400;
    let ago_days = |d: i64| ago(NOW, NOW - d * day);
    let eleven = |y: &str| trf("card.ago_y_mo", &[("y", y), ("mo", "11")]);
    assert_eq!(ago_days(365 + 359), eleven("1"));
    for d in [360, 361, 364] {
        assert_eq!(ago_days(365 + d), eleven("1"), "{d} days into the year");
        assert_eq!(ago_days(d), trf("card.ago_mo", &[("mo", "11")]));
    }
    assert_eq!(ago_days(730), trf("card.ago_y", &[("y", "2")]));
    assert_eq!(ago_days(365), trf("card.ago_y", &[("y", "1")]));
}
