use super::*;
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::Platform;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::sync::mpsc::channel;

const NOW: i64 = 1_796_000_000; // 2026-11-30

fn say(a: &mut App, who: &str, text: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", who, text, 1);
    m.extra.send = None;
    m.extra.mine = false; // received, not a line of yours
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
            (Platform::Twitch, "bob", Some("x_7"), Some(42)),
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
            (Platform::Twitch, "bob", Some("x_7"))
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
    let mut m = crate::sendmark::stand_in(Platform::Kick, "x_7", "kim", "hey", 1);
    m.extra.send = None;
    m.extra.mine = false; // received, not a line of yours
    m.uid = Some("kick_9".to_string());
    a.channels[0].extra.push((Platform::Kick, "x_7".into()));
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

// ---- report a person ---------------------------------------------------------

fn card_of_bob(f: &std::sync::Arc<crate::hsauth::testkit::Fake>, id: Option<&str>) -> App {
    let mut a = on_cursor();
    a.feed = crate::app::Feed::Live {
        rx: channel().1,
        start: std::time::Instant::now(),
        connected: true,
    };
    a.hs = Some(crate::hsauth::testkit::client(f));
    let (tx, rx) = channel();
    open_with(&mut a, |_, _, _, _| rx);
    tx.send(Got::Info(Some(Info {
        registered: id.is_some(),
        profile_id: id.map(str::to_string),
        rows: Vec::new(),
        ..Info::default()
    })))
    .unwrap();
    pump(&mut a);
    a
}

fn type_text(a: &mut App, text: &str) {
    for ch in text.chars() {
        press(a, KeyCode::Char(ch));
    }
}

#[test]
fn r_reports_the_person_in_three_steps_and_sends_nothing_before_the_y() {
    use crate::hsauth::testkit::Fake;
    // the card asks the account for its note on them first; the report is the second call
    let f = Fake::new(vec![
        Ok((200, json!({"note": ""}))),
        Ok((200, json!({"success": true}))),
    ]);
    let mut a = card_of_bob(&f, Some("u7"));
    let sent = |f: &std::sync::Arc<Fake>| {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.1.ends_with("/api/cli/report"))
            .count()
    };
    press(&mut a, KeyCode::Char('r'));
    let s = screen(&a).join("\n");
    assert!(
        s.contains("report bob — pick a reason: 1 spam · 2 harassment"),
        "{s}"
    );
    // a key that is no reason's number asks again
    press(&mut a, KeyCode::Char('x'));
    press(&mut a, KeyCode::Char('9'));
    assert!(screen(&a).join("\n").contains("pick a reason"));
    press(&mut a, KeyCode::Char('2'));
    let s = screen(&a).join("\n");
    assert!(s.contains("report bob for harassment — type a note"), "{s}");
    type_text(&mut a, "keeps {name} at it");
    press(&mut a, KeyCode::Backspace);
    press(&mut a, KeyCode::Enter);
    let s = screen(&a).join("\n");
    assert!(
        s.contains("send this report of bob for harassment · “keeps {name} at i”? y/n"),
        "{s}"
    );
    assert_eq!(sent(&f), 0, "nothing sent yet");
    press(&mut a, KeyCode::Char('y'));
    for _ in 0..4 {
        if a.status.as_deref() == Some(tr("feedact.reported")) {
            break;
        }
        let m = a
            .special
            .social_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("the report answered");
        a.special.social_tx.send(m).unwrap();
        crate::talk::drain(&mut a);
    }
    assert_eq!(a.status.as_deref(), Some(tr("feedact.reported")));
    assert_eq!(sent(&f), 1);
    let seen = f.seen.lock().unwrap();
    let seen: Vec<_> = seen
        .iter()
        .filter(|s| s.1.ends_with("/api/cli/report"))
        .collect();
    assert_eq!(seen[0].0, "POST");
    assert_eq!(
        seen[0].3,
        Some(
            json!({"content_id": "u7", "content_type": "user", "reason": "harassment",
            "details": "keeps {name} at i"})
        )
    );
    assert_eq!(a.mode, InputMode::Card, "the card stays open");
    assert!(a.card.as_ref().is_some_and(|c| c.report.is_none()));
}

#[test]
fn esc_at_any_step_or_any_key_but_y_at_the_last_sends_nothing() {
    use crate::hsauth::testkit::Fake;
    let f = Fake::new(vec![Ok((200, json!({"note": ""})))]);
    let mut a = card_of_bob(&f, Some("u7"));
    press(&mut a, KeyCode::Char('r'));
    press(&mut a, KeyCode::Esc);
    assert!(a.card.as_ref().is_some_and(|c| c.report.is_none()));
    assert_eq!(
        a.mode,
        InputMode::Card,
        "esc stopped the report, not the card"
    );
    press(&mut a, KeyCode::Char('r'));
    press(&mut a, KeyCode::Char('1'));
    type_text(&mut a, "spam");
    press(&mut a, KeyCode::Esc);
    assert!(a.card.as_ref().is_some_and(|c| c.report.is_none()));
    press(&mut a, KeyCode::Char('r'));
    press(&mut a, KeyCode::Char('3'));
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Char('n'));
    assert!(a.card.as_ref().is_some_and(|c| c.report.is_none()));
    press(&mut a, KeyCode::Char('r'));
    press(&mut a, KeyCode::Char('1'));
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Enter);
    assert!(
        a.card.as_ref().is_some_and(|c| c.report.is_none()),
        "enter is not a yes"
    );
    assert!(
        !f.seen
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.1.ends_with("/api/cli/report")),
        "nothing was sent"
    );
}

#[test]
fn nobody_to_report_without_a_heatsync_account_on_the_card() {
    use crate::hsauth::testkit::Fake;
    let f = Fake::new(vec![]);
    let mut a = card_of_bob(&f, None);
    press(&mut a, KeyCode::Char('r'));
    assert_eq!(a.status.as_deref(), Some(tr("card.report_none")));
    assert!(a.card.as_ref().is_some_and(|c| c.report.is_none()));
    // your own login is not asked for: signed out the report begins the same
    let mut b = card_of_bob(&f, Some("u7"));
    b.hs = None;
    press(&mut b, KeyCode::Char('r'));
    assert!(matches!(
        b.card.as_ref().and_then(|c| c.report.as_ref()),
        Some(report::Report::Reason)
    ));
    // the demo calls nothing out
    let mut d = on_cursor();
    report_person_with(&mut d, |_, _, _, _| channel().1);
    assert_eq!(d.status.as_deref(), Some(tr("input.talk_no_login")));
    // an id that is not an id's shape is never sent into a body
    let mut c = card_of_bob(&f, Some("u7 \n{}"));
    press(&mut c, KeyCode::Char('r'));
    assert_eq!(c.status.as_deref(), Some(tr("card.report_none")));
}

#[test]
fn signed_out_a_report_of_a_person_goes_to_the_no_account_door_with_no_token() {
    use crate::hsauth::testkit::Fake;
    let f = Fake::new(vec![]);
    let public = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = card_of_bob(&f, Some("u7"));
    a.hs = None;
    a.special.public = public.clone();
    press(&mut a, KeyCode::Char('r'));
    // 6 = doxxing, a note, y
    press(&mut a, KeyCode::Char('6'));
    type_text(&mut a, "posted my address");
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Char('y'));
    let m = a
        .special
        .social_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("the report answered");
    a.special.social_tx.send(m).unwrap();
    crate::talk::drain(&mut a);
    assert_eq!(a.status.as_deref(), Some(tr("feedact.reported")));
    let seen = public.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].1, "https://heatsync.org/api/report/anon");
    assert_eq!(seen[0].2, None, "no bearer, ever");
    let body = seen[0].3.as_ref().unwrap();
    assert_eq!(body["content_id"], "u7");
    assert_eq!(body["content_type"], "user");
    assert_eq!(body["reason"], "doxxing");
    assert_eq!(body["details"], "posted my address");
}

#[test]
fn s_opens_their_chat_stats_page_and_a_display_name_has_none() {
    let mut a = on_cursor();
    open_with(&mut a, |_, _, _, _| channel().1);
    press(&mut a, KeyCode::Char('s'));
    assert_eq!(
        crate::openurl::opened().last().map(String::as_str),
        Some("https://heatsync.org/chatter/twitch/bob")
    );
    let page = crate::copyto::chatter_page;
    assert_eq!(
        page(Platform::Youtube, "@Zed").as_deref(),
        Some("https://heatsync.org/chatter/youtube/%40Zed")
    );
    assert_eq!(page(Platform::Youtube, "Zed Smith"), None);
    assert_eq!(page(Platform::Kick, "a/b"), None);
    a.card.as_mut().unwrap().platform = Platform::Youtube;
    a.card.as_mut().unwrap().user = "Zed Smith".into();
    press(&mut a, KeyCode::Char('s'));
    assert_eq!(a.status.as_deref(), Some(tr("card.no_stats")));
}

#[test]
fn capital_c_clips_from_the_card_and_the_demo_and_a_missing_login_say_why() {
    let mut a = on_cursor();
    open_with(&mut a, |_, _, _, _| channel().1);
    press(&mut a, KeyCode::Char('C'));
    assert_eq!(a.status.as_deref(), Some(tr("panel.demo_account")));
    a.feed = crate::app::Feed::Live {
        rx: channel().1,
        start: std::time::Instant::now(),
        connected: true,
    };
    a.hs = None;
    press(&mut a, KeyCode::Char('C'));
    assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
    assert_eq!(a.mode, InputMode::Card, "the card stays up");
}

#[test]
fn with_ban_reasons_x_always_asks_and_a_digit_bans_with_that_reason() {
    let mut a = on_cursor();
    a.confirm_ban = false;
    a.ban_reasons = vec!["spam".into(), "hate".into()];
    open_with(&mut a, |_, _, _, _| channel().1);
    press(&mut a, KeyCode::Char('X'));
    let asked = a.status.clone().unwrap_or_default();
    assert!(asked.contains("1 spam · 2 hate"), "{asked}");
    assert!(
        a.ban_ask.is_some(),
        "reasons make it ask even with confirm_ban off"
    );
    press(&mut a, KeyCode::Char('7'));
    assert!(a.ban_ask.is_none(), "a digit with no reason is a no");
    press(&mut a, KeyCode::Char('X'));
    press(&mut a, KeyCode::Char('2'));
    assert!(a.ban_ask.is_none(), "the pick answered it");
    assert_ne!(a.status.as_deref(), Some(tr("input.ban_not")));
    assert_eq!(a.mode, InputMode::Card);
}

// ---- report a person from the cursor -----------------------------------------

#[test]
fn bang_on_a_chat_line_reports_the_person_through_the_cards_own_report() {
    use crate::hsauth::testkit::Fake;
    let f = Fake::new(vec![
        Ok((200, json!({"note": ""}))),
        Ok((200, json!({"success": true}))),
    ]);
    let mut a = on_cursor();
    a.feed = crate::app::Feed::Live {
        rx: channel().1,
        start: std::time::Instant::now(),
        connected: true,
    };
    a.hs = Some(crate::hsauth::testkit::client(&f));
    let (tx, rx) = channel();
    report_person_with(&mut a, |_, _, _, _| rx);
    assert_eq!(
        a.mode,
        InputMode::Card,
        "the card opens on the line's person"
    );
    assert!(
        a.card.as_ref().is_some_and(|c| c.report.is_none()),
        "nothing to ask until the card knows an account"
    );
    tx.send(Got::Info(Some(Info {
        registered: true,
        profile_id: Some("u7".into()),
        rows: Vec::new(),
        ..Info::default()
    })))
    .unwrap();
    pump(&mut a);
    assert!(
        matches!(
            a.card.as_ref().and_then(|c| c.report.as_ref()),
            Some(report::Report::Reason)
        ),
        "the reason list is up"
    );
    // the card's own steps, unchanged: reason, note, y
    press(&mut a, KeyCode::Char('1'));
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Char('y'));
    for _ in 0..4 {
        if a.status.as_deref() == Some(tr("feedact.reported")) {
            break;
        }
        let m = a
            .special
            .social_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("the report answered");
        a.special.social_tx.send(m).unwrap();
        crate::talk::drain(&mut a);
    }
    assert_eq!(a.status.as_deref(), Some(tr("feedact.reported")));
    let seen = f.seen.lock().unwrap();
    let sent: Vec<_> = seen
        .iter()
        .filter(|s| s.1.ends_with("/api/cli/report"))
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].3.as_ref().unwrap()["content_id"], "u7");
    assert_eq!(sent[0].3.as_ref().unwrap()["content_type"], "user");
}

#[test]
fn a_report_from_the_cursor_in_the_demo_never_opens_a_card_and_a_stranger_says_so() {
    let mut a = on_cursor();
    a.hs = None;
    report_person_with(&mut a, |_, _, _, _| channel().1);
    assert_eq!(a.mode, InputMode::Cursor);
    assert!(a.card.is_none());
    assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
    // a login, but the card finds no heatsync account behind them
    use crate::hsauth::testkit::Fake;
    let f = Fake::new(vec![]);
    let mut b = on_cursor();
    b.feed = crate::app::Feed::Live {
        rx: channel().1,
        start: std::time::Instant::now(),
        connected: true,
    };
    b.hs = Some(crate::hsauth::testkit::client(&f));
    let (tx, rx) = channel();
    report_person_with(&mut b, |_, _, _, _| rx);
    tx.send(Got::Info(Some(Info {
        registered: false,
        profile_id: None,
        rows: Vec::new(),
        ..Info::default()
    })))
    .unwrap();
    pump(&mut b);
    assert_eq!(b.status.as_deref(), Some(tr("card.report_none")));
    assert!(b.card.as_ref().is_some_and(|c| c.report.is_none()));
}

#[test]
fn the_cursor_key_and_the_line_menu_row_both_reach_it_and_a_post_keeps_its_own_report() {
    // the key reaches the person's report (not the feed post's "only on a feed post"): with no login it says so
    let mut a = on_cursor();
    a.hs = None;
    press(&mut a, KeyCode::Char('!'));
    assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
    // the menu lists it beside mute and block, with the key that runs it
    let mut b = on_cursor();
    press(&mut b, KeyCode::Enter);
    let p = b.tab_pick.as_ref().expect("the line menu is up");
    let ids = p.menu_ids();
    assert!(ids.contains(&"report"), "{ids:?}");
    assert_eq!(p.menu_key(Some('!')), Some('!'));
    let at = |id| ids.iter().position(|r| *r == id).unwrap();
    assert!(at("block") < at("report"), "beside mute and block");
}

#[test]
fn pronouns_off_on_the_account_asks_for_none_and_shows_none() {
    let open_on = |a: &mut App| {
        let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "kim", "hey", 1);
        m.extra.send = None;
        m.extra.mine = false; // received, not a line of yours
        m.uid = Some("42".to_string());
        a.channels[0].record(m, 1);
        a.mode = InputMode::Normal;
        a.focus = 0;
        press(a, KeyCode::Char('v'));
        let asked = std::cell::Cell::new(None);
        let (tx, rx) = channel();
        open_with(a, |_, _, _, uid| {
            asked.set(Some(uid));
            rx
        });
        (asked.get(), tx)
    };
    let mut a = app();
    let (asked, _tx) = open_on(&mut a);
    assert_eq!(
        asked,
        Some(Some(42)),
        "on by default: pronoundb is asked by the twitch id"
    );
    let mut a = app();
    a.show.pronouns = false;
    let (asked, tx) = open_on(&mut a);
    assert_eq!(asked, Some(None), "off: nothing is asked");
    // an answer that still comes (the demo) is dropped
    tx.send(Got::Pronouns(Some("he/they".into()))).unwrap();
    pump(&mut a);
    assert_eq!(a.card.as_ref().unwrap().pronouns, None);
}

#[test]
fn a_plus_members_card_names_the_mark_and_how_long_and_a_stranger_has_no_line() {
    let line = |l: &Line| {
        l.spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>()
    };
    let l = plus_line(NOW - 400 * 86_400, NOW);
    assert_eq!(line(&l), " H heatsync plus 1y 1mo");
    // the mark wears the colour of its step: 13 months is the 12-month step, white
    assert_eq!(l.spans[1].style, crate::palette::plus_mark(13));
    // from the cursor: the sender's look decides
    let mut a = on_cursor();
    a.paints.insert_for_test(
        "42",
        crate::paints::UserLook {
            plus: Some(crate::clock::now_secs() as i64 - 90 * 86_400),
            ..Default::default()
        },
    );
    let (_tx, rx) = channel();
    open_with(&mut a, |_, _, _, _| rx);
    assert!(a.card.as_ref().unwrap().plus.is_some());
    let s = screen(&a).join("\n");
    assert!(s.contains("H heatsync plus 3mo"), "{s}");
    // and a name no plus look holds shows none
    press(&mut a, KeyCode::Esc);
    let (_tx, rx) = channel();
    open_named_with(&mut a, Platform::Twitch, "alice", |_, _, _, _| rx);
    assert_eq!(a.card.as_ref().unwrap().plus, None);
    assert!(!screen(&a).join("\n").contains("heatsync plus"));
}

// ---- the card's colours ------------------------------------------------------

fn card_of(a: &mut App, who: &str) {
    let (_tx, rx) = channel();
    open_named_with(a, Platform::Twitch, who, |_, _, _, _| rx);
}

fn span_of<'a>(l: &'a Line<'static>, text: &str) -> &'a Span<'static> {
    l.spans
        .iter()
        .find(|s| s.content.contains(text))
        .unwrap_or_else(|| panic!("no span {text:?} in {l}"))
}

#[test]
fn the_name_wears_the_persons_colour_and_a_fact_of_time_is_dim() {
    crate::layout::pretend_colorterm(true);
    let mut a = on_cursor();
    card_of(&mut a, "bob");
    a.card.as_mut().unwrap().color = Some("#ff00ff".into());
    a.card.as_mut().unwrap().load = Load::Got(parse(
        &json!({"profile": {"twitch_created_at": "2022-08-30T00:00:00Z"},
                "followage": {"followedAt": "2026-09-01T00:00:00Z"}}),
        NOW,
    ));
    let c = a.card.as_ref().unwrap();
    let ls = lines(c, 60, None);
    let name = span_of(&ls[0], "bob");
    assert_eq!(name.style.fg, Some(Color::Rgb(255, 0, 255)), "{ls:?}");
    assert!(name.style.add_modifier.contains(Modifier::BOLD));
    // the platform word wears the platform's colour, not plain white
    assert_eq!(
        span_of(&ls[0], "twitch").style.fg,
        palette::platform(Platform::Twitch).fg
    );
    // labels and the age / follow facts are white like the ext's card
    let age = ls.iter().find(|l| l.to_string().contains("4y")).unwrap();
    assert_eq!(age.spans[0].style.fg, palette::TEXT.fg);
    assert_eq!(span_of(age, "4y").style.fg, palette::TEXT.fg);
    assert_eq!(palette::TEXT.fg, Some(Color::White));
    // no dim gray anywhere on the card: labels, pronouns, notes and headings read white too
    let gray = Some(palette::READ);
    assert!(
        ls.iter()
            .flat_map(|l| &l.spans)
            .all(|sp| sp.style.fg != gray),
        "{ls:?}"
    );
    let ch = ls.iter().find(|l| l.to_string().contains("3mo")).unwrap();
    assert_eq!(span_of(ch, "3mo").style.fg, palette::TEXT.fg);
    crate::layout::pretend_colorterm(false);
}

#[test]
fn the_name_wears_their_paint_as_a_chat_row_does_and_meta_stays_dim() {
    use crate::paints::UserLook;
    crate::layout::pretend_colorterm(true);
    let mut a = on_cursor();
    let look = UserLook {
        paint: heatsync_core::paint::Paint::from_7tv(
            &json!({"function": "SOLID", "color": 0x336699ffu32 as i32}),
        ),
        stv: true,
        ..Default::default()
    };
    assert!(look.paint.is_some());
    a.paints.insert_for_test("42", look);
    card_of(&mut a, "bob");
    let c = a.card.as_ref().unwrap();
    let l = name_look(&a, c);
    let ls = lines(c, 60, l.as_deref());
    assert_eq!(
        span_of(&ls[0], "bob").style.fg,
        Some(Color::Rgb(0x33, 0x66, 0x99)),
        "{ls:?}"
    );
    // 7tv paints switched off draw the plain name colour, as a row does
    a.show.seventv = false;
    let c = a.card.as_ref().unwrap();
    let l = name_look(&a, c);
    assert!(l.as_deref().is_some_and(|l| l.paint.is_none()));
    // the real draw carries it: bob's first cell on screen
    a.show.seventv = true;
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, &a)).unwrap();
    let b = t.backend().buffer();
    let row0: String = (0..80).map(|x| b[(x, 0)].symbol()).collect();
    let x = row0.find("bob").expect("the name is on the top row") as u16;
    assert_eq!(b[(x, 0)].fg, Color::Rgb(0x33, 0x66, 0x99));
    crate::layout::pretend_colorterm(false);
}

#[test]
fn a_failed_ask_is_red_and_following_tones_are_the_extensions() {
    let mut a = on_cursor();
    card_of(&mut a, "bob");
    a.card.as_mut().unwrap().load = Load::Failed;
    let ls = lines(a.card.as_ref().unwrap(), 60, None);
    assert_eq!(
        span_of(
            ls.iter().find(|l| l.to_string().contains('—')).unwrap(),
            "—"
        )
        .style,
        palette::OVER
    );
    assert_eq!(value_style("you", "x"), Style::new().fg(Color::Cyan));
    assert_eq!(value_style("they", "x"), Style::new().fg(Color::Magenta));
    assert_eq!(value_style("rel", "x"), palette::WARN);
}

#[test]
fn counts_and_ages_are_white() {
    for k in [
        "age",
        "ch_follow",
        "seen",
        "posts",
        "followers",
        "following",
    ] {
        assert_eq!(value_style(k, "6y 5mo"), palette::TEXT, "{k}");
    }
    assert_eq!(value_style("", "looking up"), palette::TEXT);
    assert_eq!(value_style("", FAILED), palette::OVER);
}

// "follow on twitch" / "follow on kick" / "subscribe on youtube": the card names a streamer's own page on each platform
// they are on, as words with the address in them, and only those
fn link_lines(a: &App) -> Vec<String> {
    let c = a.card.as_ref().unwrap();
    lines(c, 80, None)
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .filter(|t| t.contains("https://"))
        .collect()
}

#[test]
fn the_profile_names_the_pages_of_the_platforms_it_has() {
    let v = json!({"profile": {
        "twitch_username": "Zq_7", "kick_username": "zq-7",
        "youtube_channel_id": "UCabcdefghijklmnopqrstuv", "youtube_username": "ignored"
    }});
    assert_eq!(
        parse(&v, NOW).pages,
        [
            (Platform::Twitch, "Zq_7".to_string()),
            (Platform::Kick, "zq-7".to_string()),
            (Platform::Youtube, "UCabcdefghijklmnopqrstuv".to_string()),
        ]
    );
    // the card's own display identity wins; a name that is no name is no page
    let v = json!({"profile": {
        "twitch_username": "old", "display_identity": {"twitch": "new"},
        "kick_username": "a/b", "youtube_username": "@zq7"
    }});
    assert_eq!(
        parse(&v, NOW).pages,
        [
            (Platform::Twitch, "new".to_string()),
            (Platform::Youtube, "@zq7".to_string()),
        ]
    );
    assert!(parse(
        &json!({"profile": {"is_anonymous": true, "twitch_username": "x"}}),
        NOW
    )
    .pages
    .is_empty());
}

#[test]
fn a_card_lists_the_follow_pages_it_knows_and_nothing_else() {
    let mut a = on_cursor();
    press(&mut a, KeyCode::Esc);
    let (tx, rx) = channel();
    open_named_with(&mut a, Platform::Twitch, "bob", |_, _, _, _| rx);
    // no answer yet: the name the card was opened on is a twitch name
    assert_eq!(
        link_lines(&a),
        [" follow on twitch: https://www.twitch.tv/bob"]
    );
    tx.send(Got::Info(Some(Info {
        registered: true,
        pages: vec![
            (Platform::Kick, "bob-k".into()),
            (Platform::Youtube, "@bobtube".into()),
        ],
        ..Info::default()
    })))
    .unwrap();
    pump(&mut a);
    assert_eq!(
        link_lines(&a),
        [
            " follow on twitch: https://www.twitch.tv/bob",
            " follow on kick: https://kick.com/bob-k",
            " subscribe on youtube: https://www.youtube.com/@bobtube",
        ]
    );
    // a link is blue and underlined, like any link in chat, so it reads as one
    let c = a.card.as_ref().unwrap();
    let all = lines(c, 80, None);
    let l = all
        .iter()
        .find(|l| l.to_string().contains("kick.com"))
        .unwrap();
    assert!(l.spans[1].style.add_modifier.contains(Modifier::UNDERLINED));
}

#[test]
fn a_youtube_chatters_name_is_not_a_channel() {
    let mut a = on_cursor();
    press(&mut a, KeyCode::Esc);
    let (_tx, rx) = channel();
    open_named_with(&mut a, Platform::Youtube, "Some Name", |_, _, _, _| rx);
    assert!(link_lines(&a).is_empty());
}
