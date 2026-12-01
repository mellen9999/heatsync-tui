//! the mod log tab: what it files, what it skips, and where Enter goes.

use super::*;
use crate::app::InputMode;
use crate::special::tests::app;

fn del(platform: Platform, channel: &str, target: Target, label: &str) -> Delete {
    Delete {
        platform,
        channel: channel.into(),
        target,
        label: label.into(),
    }
}

fn texts(app: &App) -> Vec<String> {
    let i = special::find(app, TabKind::ModLog).unwrap();
    app.channels[i]
        .messages
        .iter()
        .map(|m| {
            let n = m.note.as_ref().map_or("", |n| n.what.as_str());
            format!("{} {} {}", room_of(m), m.user, n)
        })
        .collect()
}

#[test]
fn bans_timeouts_deletes_and_clears_are_filed_with_who_and_how() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    record(
        &mut a,
        &del(
            Platform::Twitch,
            "xqc",
            Target::User("troll".into()),
            "banned",
        ),
    );
    record(
        &mut a,
        &del(
            Platform::Kick,
            "kripp",
            Target::User("spam".into()),
            "timed out 10m",
        ),
    );
    record(
        &mut a,
        &del(Platform::Twitch, "xqc", Target::All, "cleared"),
    );
    assert_eq!(
        texts(&a),
        [
            "xqc troll banned",
            "kripp spam timed out 10m",
            format!("xqc  {}", tr("proto.chat_cleared")).as_str()
        ]
    );
}

#[test]
fn a_deleted_line_names_the_author_of_the_line_we_hold() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", "bob", "hi", 1);
    m.id = Some("abc".into());
    let at = a.channels.iter().position(|c| c.name == "xqc").unwrap();
    a.channels[at].deliver(m);
    record(
        &mut a,
        &del(
            Platform::Twitch,
            "xqc",
            Target::Msg("abc".into()),
            "deleted",
        ),
    );
    assert_eq!(texts(&a), ["xqc bob deleted"]);
    // one it does not hold is still an action, with no name
    record(
        &mut a,
        &del(
            Platform::Twitch,
            "xqc",
            Target::Msg("zzz".into()),
            "deleted",
        ),
    );
    assert_eq!(texts(&a)[1], "xqc  deleted");
}

#[test]
fn youtube_and_rooms_we_do_not_have_open_are_left_out_and_a_twin_is_one_row() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    record(
        &mut a,
        &del(Platform::Youtube, "", Target::Msg("x".into()), "deleted"),
    );
    record(
        &mut a,
        &del(
            Platform::Twitch,
            "nowhere",
            Target::User("a".into()),
            "banned",
        ),
    );
    assert!(a.special.modlog.is_empty());
    let d = del(Platform::Twitch, "xqc", Target::User("a".into()), "banned");
    record(&mut a, &d);
    record(&mut a, &d);
    assert_eq!(a.special.modlog.len(), 1);
}

#[test]
fn a_tab_opened_later_holds_what_happened_before() {
    let mut a = app();
    record(
        &mut a,
        &del(Platform::Twitch, "xqc", Target::User("a".into()), "banned"),
    );
    assert!(special::find(&a, TabKind::ModLog).is_none());
    special::add(&mut a, TabKind::ModLog);
    assert_eq!(texts(&a), ["xqc a banned"]);
}

#[test]
fn enter_goes_to_the_room_of_the_newest_row_and_says_when_it_is_not_open() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    record(
        &mut a,
        &del(Platform::Kick, "kripp", Target::User("a".into()), "banned"),
    );
    a.focus = special::find(&a, TabKind::ModLog).unwrap();
    special::enter(&mut a);
    assert_eq!(a.channels[a.focus].name, "kripp");
    // a room that was parted since
    a.focus = special::find(&a, TabKind::ModLog).unwrap();
    let at = a.channels.iter().position(|c| c.name == "kripp").unwrap();
    a.channels.remove(at);
    a.emotes.remove(at);
    special::enter(&mut a);
    assert_eq!(a.channels[a.focus].kind, TabKind::ModLog);
    assert!(a.status.as_deref().unwrap_or("").contains("kripp"));
}

#[test]
fn enter_on_an_empty_tab_says_so() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    a.focus = special::find(&a, TabKind::ModLog).unwrap();
    special::enter(&mut a);
    assert_eq!(a.status.as_deref(), Some(tr("special.no_modlog")));
}

#[test]
fn the_mock_log_has_every_kind_of_action_in_both_platforms() {
    let mut a = app();
    seed_mock(&mut a);
    let t = texts(&a).join("\n");
    for w in ["banned", "timed out", "deleted", tr("proto.chat_cleared")] {
        assert!(t.contains(w), "{w} in\n{t}");
    }
    assert!(a
        .special
        .modlog
        .rows()
        .any(|r| r.platform == Platform::Kick));
    assert!(a
        .special
        .modlog
        .rows()
        .any(|r| r.platform == Platform::Twitch));
}

/// the relay's own frames, through the real parser, into the tab
#[test]
fn real_frames_become_rows() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    let frames = [
        r#"{"type":"irc:message","channel":"xqc","message":{"type":"clearchat","targetUsername":"troll","banDuration":600}}"#,
        r#"{"type":"irc:message","channel":"xqc","message":{"type":"clearchat","targetUsername":"troll2"}}"#,
        r#"{"type":"irc:message","channel":"xqc","message":{"type":"clearchat"}}"#,
    ];
    for f in frames {
        match heatsync_core::proto::parse(f) {
            heatsync_core::proto::Event::Delete { del, .. } => record(&mut a, &del),
            e => panic!("not a removal: {e:?}"),
        }
    }
    let t = texts(&a);
    assert_eq!(
        t[0],
        format!("xqc troll {}", trf("proto.timed_out", &[("dur", "10m")]))
    );
    assert_eq!(t[1], "xqc troll2 banned");
    assert_eq!(t[2], format!("xqc  {}", tr("proto.chat_cleared")));
}

#[test]
fn enter_in_the_cursor_goes_to_the_room_of_the_row_under_it() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    record(
        &mut a,
        &del(Platform::Kick, "kripp", Target::User("a".into()), "banned"),
    );
    record(
        &mut a,
        &del(Platform::Twitch, "xqc", Target::User("b".into()), "banned"),
    );
    a.focus = special::find(&a, TabKind::ModLog).unwrap();
    a.mode = InputMode::Cursor;
    let ch = &a.channels[a.focus];
    a.cursor = ch.seq - 2; // the older row: kripp
    let enter = crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Enter);
    crate::input::handle_key(&mut a, enter);
    assert_eq!(a.channels[a.focus].name, "kripp");
    assert!(a.mode == InputMode::Normal);
}

fn drawn(a: &App) -> String {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    let mut t = Terminal::new(TestBackend::new(80, 6)).unwrap();
    t.draw(|f| crate::draw::draw_active(f, f.area(), a, crate::layout::EmoteMode::Text))
        .unwrap();
    let b = t.backend().buffer();
    (0..6)
        .map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn every_row_shows_its_clock_time_whatever_the_timestamps_setting() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    record(
        &mut a,
        &del(
            Platform::Twitch,
            "xqc",
            Target::User("troll".into()),
            "banned",
        ),
    );
    a.focus = special::find(&a, TabKind::ModLog).unwrap();
    a.stamps = false;
    let (h, m) = crate::clock::hhmm(crate::clock::now_secs());
    for twelve in [false, true] {
        a.twelve = twelve;
        let want = crate::clock::label(h, m, twelve);
        assert!(drawn(&a).contains(&want), "{want} in\n{}", drawn(&a));
    }
    // a chat tab with the setting off shows none
    a.focus = a.channels.iter().position(|c| c.name == "xqc").unwrap();
    a.twelve = false;
    let mut line = crate::sendmark::stand_in(Platform::Twitch, "xqc", "bob", "hi", 1);
    line.extra.ts = crate::clock::now_secs();
    a.channels[a.focus].deliver(line);
    assert!(!drawn(&a).contains(&crate::clock::label(h, m, false)));
}
