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
        secs: None,
        at: 0,
        by: String::new(),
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
            "x_7",
            Target::User("troll".into()),
            "banned",
        ),
    );
    record(
        &mut a,
        &del(
            Platform::Kick,
            "ex_p5",
            Target::User("spam".into()),
            "timed out 10m",
        ),
    );
    record(
        &mut a,
        &del(Platform::Twitch, "x_7", Target::All, "cleared"),
    );
    assert_eq!(
        texts(&a),
        [
            "x_7 troll banned",
            "ex_p5 spam timed out 10m",
            format!("x_7  {}", tr("proto.chat_cleared")).as_str()
        ]
    );
}

#[test]
fn a_deleted_line_names_the_author_of_the_line_we_hold() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "bob", "hi", 1);
    m.id = Some("abc".into());
    let at = a.channels.iter().position(|c| c.name == "x_7").unwrap();
    a.channels[at].deliver(m);
    record(
        &mut a,
        &del(
            Platform::Twitch,
            "x_7",
            Target::Msg("abc".into()),
            "deleted",
        ),
    );
    assert_eq!(texts(&a), ["x_7 bob deleted"]);
    // one it does not hold is still an action, with no name
    record(
        &mut a,
        &del(
            Platform::Twitch,
            "x_7",
            Target::Msg("zzz".into()),
            "deleted",
        ),
    );
    assert_eq!(texts(&a)[1], "x_7  deleted");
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
    let d = del(Platform::Twitch, "x_7", Target::User("a".into()), "banned");
    record(&mut a, &d);
    record(&mut a, &d);
    assert_eq!(a.special.modlog.len(), 1);
}

#[test]
fn a_tab_opened_later_holds_what_happened_before() {
    let mut a = app();
    record(
        &mut a,
        &del(Platform::Twitch, "x_7", Target::User("a".into()), "banned"),
    );
    assert!(special::find(&a, TabKind::ModLog).is_none());
    special::add(&mut a, TabKind::ModLog);
    assert_eq!(texts(&a), ["x_7 a banned"]);
}

#[test]
fn enter_goes_to_the_room_of_the_newest_row_and_says_when_it_is_not_open() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    record(
        &mut a,
        &del(Platform::Kick, "ex_p5", Target::User("a".into()), "banned"),
    );
    a.focus = special::find(&a, TabKind::ModLog).unwrap();
    special::enter(&mut a);
    assert_eq!(a.channels[a.focus].name, "ex_p5");
    // a room that was parted since
    a.focus = special::find(&a, TabKind::ModLog).unwrap();
    let at = a.channels.iter().position(|c| c.name == "ex_p5").unwrap();
    a.channels.remove(at);
    a.emotes.remove(at);
    special::enter(&mut a);
    assert_eq!(a.channels[a.focus].kind, TabKind::ModLog);
    assert!(a.status.as_deref().unwrap_or("").contains("ex_p5"));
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
        r#"{"type":"irc:message","channel":"x_7","message":{"type":"clearchat","targetUsername":"troll","banDuration":600}}"#,
        r#"{"type":"irc:message","channel":"x_7","message":{"type":"clearchat","targetUsername":"troll2"}}"#,
        r#"{"type":"irc:message","channel":"x_7","message":{"type":"clearchat"}}"#,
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
        format!("x_7 troll {}", trf("proto.timed_out", &[("dur", "10m")]))
    );
    assert_eq!(t[1], "x_7 troll2 banned");
    assert_eq!(t[2], format!("x_7  {}", tr("proto.chat_cleared")));
}

#[test]
fn enter_in_the_cursor_goes_to_the_room_of_the_row_under_it() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    record(
        &mut a,
        &del(Platform::Kick, "ex_p5", Target::User("a".into()), "banned"),
    );
    record(
        &mut a,
        &del(Platform::Twitch, "x_7", Target::User("b".into()), "banned"),
    );
    a.focus = special::find(&a, TabKind::ModLog).unwrap();
    a.mode = InputMode::Cursor;
    let ch = &a.channels[a.focus];
    a.cursor = ch.seq - 2; // the older row: ex_p5
    let enter = crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Enter);
    crate::input::handle_key(&mut a, enter);
    assert_eq!(a.channels[a.focus].name, "ex_p5");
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
            "x_7",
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
    a.focus = a.channels.iter().position(|c| c.name == "x_7").unwrap();
    a.twelve = false;
    let mut line = crate::sendmark::stand_in(Platform::Twitch, "x_7", "bob", "hi", 1);
    line.extra.ts = crate::clock::now_secs();
    a.channels[a.focus].deliver(line);
    assert!(!drawn(&a).contains(&crate::clock::label(h, m, false)));
}

// ---- enter on a mention: the line in its room ----

use crate::mentions::Mention;
use heatsync_core::scroll;

fn said_in_x_7(a: &mut App, id: Option<&str>, user: &str, text: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", user, text, 1);
    m.extra.send = None;
    m.id = id.map(str::to_string);
    a.channels[0].record(m, 1);
}

fn pinged(id: Option<&str>, user: &str, text: &str) -> Mention {
    Mention {
        platform: Platform::Twitch,
        channel: "x_7".into(),
        user: user.into(),
        color: None,
        text: text.into(),
        id: id.map(str::to_string),
        at: 0,
        emotes: Vec::new(),
    }
}

/// the mentions tab, focused, holding these.
fn on_mentions(a: &mut App, ms: Vec<Mention>) {
    special::add(a, TabKind::Mentions);
    for m in ms {
        special::mention(a, m, false);
    }
    a.focus = special::find(a, TabKind::Mentions).unwrap();
}

/// the text of the line the message cursor stands on.
fn under_cursor(a: &App) -> String {
    let ch = &a.channels[a.focus];
    let i = scroll::index_of(ch.seq, ch.messages.len(), a.cursor).expect("a cursor on a held line");
    ch.messages[i].text.clone()
}

#[test]
fn enter_on_a_mention_lands_the_cursor_on_the_line_by_its_id() {
    let mut a = app();
    said_in_x_7(&mut a, Some("m1"), "bob", "hey me");
    said_in_x_7(&mut a, Some("m2"), "bob", "hey me");
    for i in 0..20 {
        said_in_x_7(&mut a, Some(&format!("x{i}")), "al", "filler");
    }
    // the older of two identical lines pinged: the id says which
    on_mentions(&mut a, vec![pinged(Some("m1"), "bob", "hey me")]);
    special::enter(&mut a);
    assert_eq!(a.channels[a.focus].name, "x_7");
    assert_eq!(a.mode, InputMode::Cursor);
    let ch = &a.channels[a.focus];
    let at = scroll::index_of(ch.seq, ch.messages.len(), a.cursor).unwrap();
    assert_eq!(ch.messages[at].id.as_deref(), Some("m1"));
    assert!(a.status.is_none());
}

#[test]
fn a_mention_with_no_id_finds_its_line_by_who_and_what_newest_first() {
    let mut a = app();
    said_in_x_7(&mut a, None, "bob", "hey me");
    said_in_x_7(&mut a, None, "al", "something else");
    said_in_x_7(&mut a, None, "Bob", "hey me");
    on_mentions(&mut a, vec![pinged(None, "bob", "hey me")]);
    special::enter(&mut a);
    assert_eq!(a.mode, InputMode::Cursor);
    let ch = &a.channels[a.focus];
    let at = scroll::index_of(ch.seq, ch.messages.len(), a.cursor).unwrap();
    assert_eq!(at, 2, "the newest of the two");
    assert_eq!(under_cursor(&a), "hey me");
}

#[test]
fn a_line_the_room_no_longer_holds_opens_the_room_and_says_so() {
    let mut a = app();
    said_in_x_7(&mut a, Some("m9"), "al", "hello");
    on_mentions(&mut a, vec![pinged(Some("gone"), "bob", "hey me")]);
    special::enter(&mut a);
    assert_eq!(a.channels[a.focus].name, "x_7", "the room is open");
    assert_eq!(
        a.mode,
        InputMode::Normal,
        "no cursor on a line that is not there"
    );
    assert_eq!(
        a.status.as_deref(),
        Some(trf("special.line_gone", &[("chan", "x_7")]).as_str())
    );
}

#[test]
fn in_the_cursor_enter_takes_the_row_under_it_not_the_newest() {
    let mut a = app();
    said_in_x_7(&mut a, Some("m1"), "bob", "first ping");
    said_in_x_7(&mut a, Some("m2"), "al", "second ping");
    on_mentions(
        &mut a,
        vec![
            pinged(Some("m1"), "bob", "first ping"),
            pinged(Some("m2"), "al", "second ping"),
        ],
    );
    let tab = a.focus;
    a.mode = InputMode::Normal;
    let key = |a: &mut App, c: char| {
        crate::input::handle_key(
            a,
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char(c),
                crossterm::event::KeyModifiers::NONE,
            ),
        )
    };
    key(&mut a, 'v');
    key(&mut a, 'k');
    assert_eq!(under_cursor(&a), "first ping");
    crate::input::handle_key(
        &mut a,
        crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ),
    );
    assert_ne!(a.focus, tab, "went to the room");
    assert_eq!(a.mode, InputMode::Cursor);
    assert_eq!(under_cursor(&a), "first ping");
}

fn frame(raw: &str) -> Named {
    match heatsync_core::proto::parse(raw) {
        heatsync_core::proto::Event::ModBy(n) => n,
        e => panic!("{e:?}"),
    }
}

fn act_frame(action: &str, target: &str, by: &str) -> Named {
    frame(&format!(
        r#"{{"type":"modlog:action","broadcasterLogin":"x_7","action":"{action}","target":"{target}","actor":"{by}","at":{}}}"#,
        crate::clock::now_secs() * 1000
    ))
}

#[test]
fn twitchs_frame_names_the_mod_on_the_row_its_echo_wrote_either_way_round() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    let ban = |who: &str| del(Platform::Twitch, "x_7", Target::User(who.into()), "banned");
    // the echo first, the frame after
    record(&mut a, &ban("troll"));
    assert_eq!(texts(&a), ["x_7 troll banned"]);
    named(&mut a, act_frame("ban", "troll", "modman"));
    assert_eq!(texts(&a), ["x_7 troll banned by modman"]);
    // the frame first, the echo after
    named(&mut a, act_frame("ban", "cat", "othermod"));
    assert_eq!(texts(&a).len(), 1, "a frame alone adds no row");
    record(&mut a, &ban("cat"));
    assert_eq!(texts(&a)[1], "x_7 cat banned by othermod");
}

#[test]
fn an_unban_and_a_lifted_timeout_are_rows_of_their_own_naming_the_mod() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    named(&mut a, act_frame("unban", "troll", "modman"));
    named(&mut a, act_frame("untimeout", "cat", "modman"));
    assert_eq!(
        texts(&a),
        [
            "x_7 troll unbanned by modman",
            "x_7 cat timeout lifted by modman"
        ]
    );
    // the filter's unban action finds both
    let rows: Vec<_> = a.special.modlog.rows().map(|r| r.kind).collect();
    assert_eq!(rows, [Kind::Unban, Kind::Unban]);
}

#[test]
fn a_frame_for_a_room_not_open_here_files_nothing() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    let n = frame(
        r#"{"type":"modlog:action","broadcasterLogin":"nowhere","action":"unban","target":"b","actor":"c"}"#,
    );
    named(&mut a, n);
    assert!(a.special.modlog.is_empty());
}

#[test]
fn kicks_own_moderator_name_is_on_its_row() {
    let mut a = app();
    special::add(&mut a, TabKind::ModLog);
    let mut d = del(
        Platform::Kick,
        "ex_p5",
        Target::User("spam".into()),
        "timed out 10m",
    );
    d.by = "Modguy".into();
    record(&mut a, &d);
    assert_eq!(texts(&a), ["ex_p5 spam timed out 10m by Modguy"]);
}
