use super::*;
use crate::app::Feed;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use std::sync::mpsc::channel;
use std::time::Instant;

fn press(a: &mut App, c: KeyCode) {
    crate::input::handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
}

fn type_keys(a: &mut App, keys: &str) {
    for c in keys.chars() {
        press(a, KeyCode::Char(c));
    }
}

/// an app that saves, with a settings folder of its own that this test alone sees.
fn saving() -> (App, std::path::PathBuf) {
    let dir = crate::config::own_test_dir();
    let mut a = app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    (a, dir)
}

fn file_in(dir: &std::path::Path) -> String {
    // saves are written by their own thread: what a key did is on the disk once that thread is empty
    crate::saver::flush();
    std::fs::read_to_string(dir.join("config")).unwrap_or_default()
}

/// the row the cursor is on.
fn on(a: &App) -> &'static str {
    picked(&a.settings).map_or("reset", |r| r.key)
}

/// go to the row named `key`: filter to it, then clear the filter and walk there, so the cursor is on it
/// in the full list.
fn go_to(a: &mut App, key: &str) {
    press(a, KeyCode::Char('g'));
    let at = rows::ROWS.iter().position(|r| r.key == key).unwrap();
    // one more: the reset item sits above the first row
    for _ in 0..=at {
        press(a, KeyCode::Char('j'));
    }
    assert_eq!(on(a), key);
}

fn screen(a: &App, w: u16, h: u16) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let b = t.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

/// the rows that flip a process-wide switch (the palette, the emote tier, the language): a test must not
/// flip them under the tests running beside it.
const GLOBAL: [&str; 4] = ["readable", "console_palette", "emotes", "lang"];

#[test]
fn reset_is_the_first_item_and_still_asks_first() {
    let mut a = app();
    press(&mut a, KeyCode::Char('s'));
    assert_eq!(on(&a), "reset");
    let lines = screen(&a, 100, 30);
    assert!(lines[1].trim_start().starts_with("reset"), "{lines:?}");
    press(&mut a, KeyCode::Char('j'));
    assert_eq!(on(&a), rows::ROWS[0].key);
    press(&mut a, KeyCode::Char('k'));
    assert_eq!(on(&a), "reset");
    for k in [KeyCode::Enter, KeyCode::Char(' ')] {
        press(&mut a, k);
        assert_eq!(a.status.as_deref(), Some(tr("settings.reset_ask")));
        press(&mut a, KeyCode::Char('n'));
        assert_eq!(a.status.as_deref(), Some(tr("settings.reset_no")));
    }
}

#[test]
fn s_opens_the_screen_and_esc_or_q_close_it() {
    let mut a = app();
    press(&mut a, KeyCode::Char('s'));
    assert_eq!(a.mode, InputMode::Settings);
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, InputMode::Normal);
    press(&mut a, KeyCode::Char('s'));
    press(&mut a, KeyCode::Char('q'));
    assert_eq!(a.mode, InputMode::Normal, "q closes, it does not quit");
}

#[test]
fn nothing_else_claims_s_in_normal_mode_and_letters_stay_in_their_own_modes() {
    // typed into the composer, s is a letter
    let mut a = app();
    press(&mut a, KeyCode::Char('i'));
    press(&mut a, KeyCode::Char('s'));
    assert_eq!(a.mode, InputMode::Insert);
    assert_eq!(a.line.text(), "s");
    // `S` is still the streamer switch
    let mut a = app();
    let before = a.alerts.streamer;
    press(&mut a, KeyCode::Char('S'));
    assert_ne!(a.alerts.streamer, before);
    assert_eq!(a.mode, InputMode::Normal);
}

#[test]
fn j_k_g_and_the_arrows_move_and_stop_at_the_ends() {
    let mut a = app();
    press(&mut a, KeyCode::Char('s'));
    assert_eq!(on(&a), "reset");
    type_keys(&mut a, "jjj");
    assert_eq!(on(&a), rows::ROWS[2].key);
    press(&mut a, KeyCode::Char('k'));
    press(&mut a, KeyCode::Up);
    assert_eq!(on(&a), rows::ROWS[0].key);
    type_keys(&mut a, "kk");
    assert_eq!(on(&a), "reset", "no wrap above the top");
    press(&mut a, KeyCode::Char('G'));
    let last = rows::ROWS.last().unwrap().key;
    assert_eq!(on(&a), last);
    press(&mut a, KeyCode::Down);
    assert_eq!(on(&a), last, "no wrap below the end");
    press(&mut a, KeyCode::Char('g'));
    assert_eq!(on(&a), "reset");
    press(&mut a, KeyCode::End);
    assert_eq!(on(&a), last);
    press(&mut a, KeyCode::Home);
    assert_eq!(on(&a), "reset");
}

#[test]
fn a_toggle_flips_the_running_app_and_writes_the_file() {
    let (mut a, dir) = saving();
    a.zebra = false;
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "zebra");
    press(&mut a, KeyCode::Enter);
    assert!(a.zebra, "applied at once");
    assert_eq!(
        a.status.as_deref(),
        Some("zebra striping: on"),
        "the footer says what happened"
    );
    assert!(file_in(&dir).contains("zebra=on\n"), "{}", file_in(&dir));
    // space flips it back, and the file follows
    press(&mut a, KeyCode::Char(' '));
    assert!(!a.zebra);
    assert!(!file_in(&dir).contains("zebra=on"), "{}", file_in(&dir));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn animate_emotes_off_holds_every_animation_on_its_first_frame_and_is_written() {
    let (mut a, dir) = saving();
    let frame = || crate::emote::render::frame_in([100u32, 100].into_iter(), 150, 200);
    assert_eq!(frame(), (1, 50), "animations play by default");
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "animate_emotes");
    press(&mut a, KeyCode::Enter);
    assert!(crate::emote::switch::still());
    assert_eq!(
        frame(),
        (0, u64::MAX),
        "the first frame, and no redraw asked"
    );
    assert!(
        file_in(&dir).contains("animate_emotes=off\n"),
        "{}",
        file_in(&dir)
    );
    press(&mut a, KeyCode::Enter);
    assert_eq!(frame(), (1, 50));
    assert!(
        !file_in(&dir).contains("animate_emotes"),
        "{}",
        file_in(&dir)
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn animate_paints_off_holds_every_paint_at_its_rest_and_is_written() {
    let (mut a, dir) = saving();
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "animate_paints");
    press(&mut a, KeyCode::Enter);
    assert!(crate::paintclock::off());
    assert!(
        file_in(&dir).contains("animate_paints=off\n"),
        "{}",
        file_in(&dir)
    );
    press(&mut a, KeyCode::Enter);
    assert!(!crate::paintclock::off());
    assert!(
        !file_in(&dir).contains("animate_paints"),
        "{}",
        file_in(&dir)
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn every_row_but_the_process_wide_ones_changes_the_app_and_comes_back() {
    // case_insensitive_emotes and heatsync_emotes are process-wide too: no test may read them mid-walk
    let _s = crate::conpal::SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (mut a, dir) = saving();
    // the adult rows ask their question first (tested apart): this device already said yes
    crate::adult::confirm().unwrap();
    press(&mut a, KeyCode::Char('s'));
    for r in rows::ROWS.iter().filter(|r| !GLOBAL.contains(&r.key)) {
        go_to(&mut a, r.key);
        let first = rows::current(&a, r.key);
        let n = rows::words(r.kind).len();
        let mut seen = vec![first.clone()];
        for _ in 1..n {
            press(&mut a, KeyCode::Enter);
            seen.push(rows::current(&a, r.key));
        }
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), n, "{}: enter walks every word once", r.key);
        press(&mut a, KeyCode::Enter);
        assert_eq!(rows::current(&a, r.key), first, "{}: and wraps", r.key);
        a.mode = InputMode::Settings;
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn h_and_l_step_a_choice_without_wrapping_and_set_a_switch_off_and_on() {
    let (mut a, dir) = saving();
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "tab_pos");
    assert_eq!(rows::current(&a, "tab_pos"), "top");
    press(&mut a, KeyCode::Char('h'));
    assert_eq!(rows::current(&a, "tab_pos"), "top", "stops at the first");
    press(&mut a, KeyCode::Char('l'));
    press(&mut a, KeyCode::Right);
    assert_eq!(rows::current(&a, "tab_pos"), "bottom");
    assert_eq!(a.tab_pos.as_str(), "bottom");
    press(&mut a, KeyCode::Left);
    assert_eq!(rows::current(&a, "tab_pos"), "right");
    go_to(&mut a, "hide_cmds");
    press(&mut a, KeyCode::Char('l'));
    press(&mut a, KeyCode::Char('l'));
    assert!(a.filters.cmds, "l is on, however often");
    press(&mut a, KeyCode::Char('h'));
    assert!(!a.filters.cmds, "h is off");
    go_to(&mut a, "clock");
    press(&mut a, KeyCode::Char('l'));
    assert_eq!(rows::current(&a, "clock"), "24h");
    press(&mut a, KeyCode::Char('l'));
    press(&mut a, KeyCode::Char('l'));
    press(&mut a, KeyCode::Char('l'));
    press(&mut a, KeyCode::Char('l'));
    press(&mut a, KeyCode::Char('l'));
    assert_eq!(
        rows::current(&a, "clock"),
        "12h+seconds",
        "stops at the last"
    );
    press(&mut a, KeyCode::Char('h'));
    assert_eq!(rows::current(&a, "clock"), "12h");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_single_keys_and_the_screen_reach_the_same_switches() {
    let mut a = app();
    press(&mut a, KeyCode::Char('t'));
    assert_eq!(rows::current(&a, "clock"), "24h");
    press(&mut a, KeyCode::Char('H'));
    assert_eq!(rows::current(&a, "clock"), "12h");
    press(&mut a, KeyCode::Char('L'));
    assert_eq!(rows::current(&a, "tab_opens_list"), "on");
    press(&mut a, KeyCode::Char('A'));
    assert_eq!(rows::current(&a, "mention_bell"), "away");
    press(&mut a, KeyCode::Char('S'));
    assert_eq!(rows::current(&a, "streamer"), "on");
    press(&mut a, KeyCode::Char('Q'));
    assert_eq!(rows::current(&a, "quiet_tabs"), "on");
    // and back through the screen
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "quiet_tabs");
    press(&mut a, KeyCode::Enter);
    assert_eq!(rows::current(&a, "quiet_tabs"), "off");
    assert!(a.alerts.quiet.is_empty());
}

#[test]
fn comments_unknown_keys_and_the_rest_of_the_file_survive_a_save() {
    let (mut a, dir) = saving();
    let before = "# my notes — keep\nfuture_key=1\n\ntab_pos=top\n  # indented note\nzebra=off\nsome_other=x y z\n";
    std::fs::write(dir.join("config"), before).unwrap();
    // as at start: the keys the file names are the file's own word (a `tab_pos=top` stays written)
    a.special.acct.pinned = crate::config::parse(before).pinned;
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "zebra");
    press(&mut a, KeyCode::Enter);
    let after = file_in(&dir);
    for kept in [
        "# my notes — keep\n",
        "future_key=1\n",
        "\ntab_pos=top\n",
        "  # indented note\n",
        "some_other=x y z\n",
    ] {
        assert!(after.contains(kept), "lost {kept:?}: {after}");
    }
    assert!(after.contains("zebra=on\n"), "{after}");
    assert!(!after.contains("zebra=off"), "{after}");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_saved_file_keeps_its_mode() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let (mut a, dir) = saving();
        let p = dir.join("config");
        std::fs::write(&p, "zebra=off\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        press(&mut a, KeyCode::Char('s'));
        go_to(&mut a, "zebra");
        press(&mut a, KeyCode::Enter);
        crate::saver::flush();
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn a_bad_value_in_the_file_shows_the_default_and_says_so() {
    let (mut a, dir) = saving();
    std::fs::write(
        dir.join("config"),
        "zebra=maybe\ntab_pos=sideways\nlang=klingon\nhide_bots=on\n",
    )
    .unwrap();
    // what a start reads from that file: the defaults stand
    let cfg = crate::config::parse(&file_in(&dir));
    assert!(!cfg.zebra && cfg.hide_bots);
    a.zebra = cfg.zebra;
    assert_eq!(
        rows::bad_in(&file_in(&dir)),
        [
            ("zebra", "maybe".to_string()),
            ("tab_pos", "sideways".to_string()),
            ("lang", "klingon".to_string()),
        ]
    );
    press(&mut a, KeyCode::Char('s'));
    let rows_on_screen = screen(&a, 100, 200);
    let zebra = rows_on_screen
        .iter()
        .find(|l| l.contains("zebra striping"))
        .expect("the row draws");
    assert!(zebra.contains("off"), "the default shows: {zebra}");
    assert!(zebra.contains('!'), "and the row is marked: {zebra}");
    go_to(&mut a, "zebra");
    let all = screen(&a, 100, 30).join("\n");
    assert!(
        all.contains("the file says maybe"),
        "the fine print names the value:\n{all}"
    );
    // the good line is not marked
    let bots = rows_on_screen
        .iter()
        .find(|l| l.contains("hide bots"))
        .unwrap();
    assert!(!bots.contains('!'), "{bots}");
    // fixing it by hand clears the mark
    press(&mut a, KeyCode::Enter);
    assert!(a.settings.bad.iter().all(|(k, _)| *k != "zebra"));
    assert!(file_in(&dir).contains("zebra=on\n"), "{}", file_in(&dir));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_file_reader_and_the_table_agree_on_what_a_value_means() {
    for r in rows::ROWS {
        for (key, kind) in rows::parts(r) {
            for w in rows::words(kind) {
                assert!(rows::accepts(kind, w), "{key} takes {w}");
            }
            assert!(!rows::accepts(kind, "not-a-word"), "{key}");
        }
    }
    // the bool spellings the reader takes
    for v in ["on", "off", "true", "false", "1", "0"] {
        assert!(rows::accepts(rows::Kind::Bool, v));
    }
    assert!(
        rows::bad_in("zebra=on\nzebra=maybe\n").len() == 1,
        "the last line counts"
    );
    assert!(rows::bad_in("zebra=maybe\nzebra=on\n").is_empty());
}

/// every key the file reader takes as a setting has a row; every row is a key the reader takes.
#[test]
fn the_screen_lists_every_key_the_config_file_understands() {
    let src = include_str!("../config.rs");
    let start = src
        .find("pub(crate) fn parse(text: &str)")
        .expect("parse in config.rs");
    let body = &src[start..];
    let end = body.find("\n}\n").unwrap();
    let body = &body[..end];
    let arms = body
        .split("match k.trim() {")
        .nth(1)
        .expect("the key match");
    let mut keys: Vec<&str> = Vec::new();
    for line in arms.lines() {
        // the match's own arms sit one level in; an arm of a match inside one (`"12h" =>`) sits deeper
        if line.len() - line.trim_start().len() != 16 {
            continue;
        }
        let t = line.trim_start();
        // an arm: `"key" => ...` or `"key" | "other" => ...`
        if let Some(rest) = t.strip_prefix('"') {
            if let Some((k, tail)) = rest.split_once('"') {
                if tail.trim_start().starts_with("=>") {
                    keys.push(k);
                }
            }
        }
    }
    assert!(keys.len() >= 20, "the scan sees the reader: {keys:?}");
    // saved state, not settings: the open tabs, the open virtual tabs, the marks that the feed, mentions and whispers were opened once, blocked emotes; lists with a
    // command of their own (`/banreason`)
    let state = [
        "channels",
        // the chats taken out of a tab on purpose, kept so a restart does not fill one back in
        "legs_off",
        "special",
        "feed_seeded",
        "mentions_seeded",
        "whispers_seeded",
        "block",
        "hidden_paints",
        "ban_reasons",
        // the site's "here" chip has no row anywhere: the `h` key in the emote list is its only switch
        "picker_here",
        // no row: `--color` and `NO_COLOR` decide colour; a `color=` line already saved is still read
        "color",
    ];
    for k in &keys {
        if !state.contains(k) {
            assert!(
                rows::ROWS
                    .iter()
                    .any(|r| rows::parts(r).iter().any(|(pk, _)| pk == k)),
                "config key {k} has no row"
            );
        }
    }
    for (key, _) in rows::ROWS.iter().flat_map(rows::parts) {
        // the stream-event keys are read by the table (`event_<word>`), not one arm each
        assert!(
            keys.contains(&key) || heatsync_core::events::Switch::of_key(key).is_some(),
            "row {key} is no config key"
        );
    }
}

#[test]
fn colour_has_no_row_and_a_saved_color_line_still_loads_and_holds() {
    assert!(rows::ROWS.iter().all(|r| r.key != "color"));
    for v in ["never", "always", "auto", "sideways"] {
        let text = format!("color={v}\n");
        // nothing on the screen can call it bad, and the file reader takes it without a word
        assert!(rows::bad_in(&text).is_empty(), "{v}");
        let cfg = crate::config::parse(&text);
        let kept = crate::config::render(&cfg);
        match crate::colour::When::parse(v) {
            Some(w) if w != crate::colour::When::Auto => {
                assert_eq!(cfg.color, w);
                assert!(kept.contains(&text), "{v} is kept when the file is saved");
            }
            _ => assert!(!kept.contains("color=")),
        }
    }
}

/// the clock row's whole state, as the three stored switches hold it.
fn clock_of(a: &App) -> (bool, bool, bool) {
    (a.stamps, a.twelve, a.stamp_seconds)
}

#[test]
fn the_three_clock_rows_are_one_that_walks_off_24h_12h_with_and_without_seconds() {
    for k in ["timestamps", "timestamp_format", "timestamp_seconds"] {
        assert!(rows::ROWS.iter().all(|r| r.key != k), "{k} has no row now");
    }
    let (mut a, dir) = saving();
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "clock");
    assert_eq!(rows::current(&a, "clock"), "off");
    let walk = [
        ("24h", (true, false, false)),
        ("24h+seconds", (true, false, true)),
        ("12h", (true, true, false)),
        ("12h+seconds", (true, true, true)),
    ];
    for (word, state) in walk {
        press(&mut a, KeyCode::Enter);
        assert_eq!(rows::current(&a, "clock"), word);
        assert_eq!(clock_of(&a), state, "{word}");
    }
    // the file keeps the three keys' own names, whole
    let text = file_in(&dir);
    for line in [
        "timestamps=on\n",
        "timestamp_format=12h\n",
        "timestamp_seconds=on\n",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
    press(&mut a, KeyCode::Enter);
    assert_eq!(rows::current(&a, "clock"), "off", "and it wraps to off");
    assert!(!a.stamps);
    assert!(
        !file_in(&dir).contains("timestamps=on"),
        "{}",
        file_in(&dir)
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn off_keeps_the_format_and_the_t_and_h_keys_still_flip_the_same_state() {
    let mut a = app();
    rows::apply(&mut a, "clock", "12h+seconds");
    rows::apply(&mut a, "clock", "off");
    assert_eq!(clock_of(&a), (false, true, true), "off leaves the choice");
    press(&mut a, KeyCode::Char('t'));
    assert_eq!(
        rows::current(&a, "clock"),
        "12h+seconds",
        "t brings it back"
    );
    press(&mut a, KeyCode::Char('H'));
    assert_eq!(rows::current(&a, "clock"), "24h+seconds");
    press(&mut a, KeyCode::Char('t'));
    assert_eq!(rows::current(&a, "clock"), "off");
}

#[test]
fn an_old_config_with_the_three_clock_lines_loads_clean_and_a_bad_one_is_marked_on_the_row() {
    let text = "timestamps=on\ntimestamp_format=12h\ntimestamp_seconds=on\n";
    assert!(rows::bad_in(text).is_empty());
    let cfg = crate::config::parse(text);
    let mut a = app();
    (a.stamps, a.twelve, a.stamp_seconds) = (cfg.timestamps, cfg.twelve, cfg.stamp_seconds);
    assert_eq!(rows::current(&a, "clock"), "12h+seconds");
    assert_eq!(
        rows::bad_in("timestamp_format=weird\n"),
        [("clock", "weird".to_string())]
    );
    assert_eq!(
        rows::bad_in("timestamps=on\ntimestamp_seconds=maybe\n"),
        [("clock", "maybe".to_string())]
    );
}

#[test]
fn the_clock_row_reaches_the_account_under_its_two_wire_names() {
    use crate::hsauth::testkit::{client, Fake};
    let f = Fake::new(vec![Ok((200, serde_json::json!({"ok": true}))); 2]);
    let (mut a, dir) = saving();
    a.hs = Some(client(&f));
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "clock");
    // off to 24h: the stamp and the format are the account's; the seconds are only this machine's
    press(&mut a, KeyCode::Enter);
    wait_calls(&mut a, &f, 2, false);
    let sent: Vec<_> = f.seen.lock().unwrap().iter().map(|s| s.3.clone()).collect();
    assert_eq!(
        sent,
        [
            Some(serde_json::json!({"patches": {"chatTimestamps": true}})),
            Some(serde_json::json!({"patches": {"timestampFormat": "24h"}})),
        ]
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_folded_children_have_no_row_of_their_own() {
    for k in ["community_mute_threshold", "search_while_typing"] {
        assert!(rows::ROWS.iter().all(|r| r.key != k), "{k} has no row now");
    }
    // the row's numbers are the words the threshold's own file line takes
    assert_eq!(&rows::CROWD[1..], &crate::config::CROWD_WORDS[..]);
    let row = |k: &str| rows::ROWS.iter().find(|r| r.key == k).unwrap();
    assert_eq!(
        rows::words(row("community_mutes").kind),
        ["off", "10", "25", "50", "100", "250"]
    );
    assert_eq!(
        rows::words(row("emote_search").kind),
        ["off", "tab", "typing"]
    );
}

#[test]
fn community_mutes_is_off_or_a_number_and_off_keeps_the_number() {
    let (mut a, dir) = saving();
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "community_mutes");
    assert_eq!(rows::current(&a, "community_mutes"), "off");
    for n in ["10", "25", "50", "100", "250"] {
        press(&mut a, KeyCode::Enter);
        assert_eq!(rows::current(&a, "community_mutes"), n);
        assert!(a.crowd.on, "{n}: the switch is on");
        assert_eq!(a.crowd.threshold.to_string(), n);
        let cfg = crate::config::parse(&file_in(&dir));
        assert!(cfg.community_mutes, "{n}");
        assert_eq!(cfg.community_mute_threshold.to_string(), n);
    }
    press(&mut a, KeyCode::Enter);
    assert_eq!(rows::current(&a, "community_mutes"), "off");
    assert!(!a.crowd.on);
    assert_eq!(a.crowd.threshold, 250, "off keeps the number");
    let cfg = crate::config::parse(&file_in(&dir));
    assert!(!cfg.community_mutes && cfg.community_mute_threshold == 250);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn emote_search_is_off_or_tab_or_typing_and_each_word_sets_both_keys() {
    let (mut a, dir) = saving();
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "emote_search");
    assert_eq!(rows::current(&a, "emote_search"), "typing", "the default");
    for (word, on, typing) in [
        ("off", false, true),
        ("tab", true, false),
        ("typing", true, true),
    ] {
        press(&mut a, KeyCode::Enter);
        assert_eq!(rows::current(&a, "emote_search"), word);
        assert_eq!((a.found.on, a.found.typing), (on, typing), "{word}");
        let cfg = crate::config::parse(&file_in(&dir));
        assert_eq!(
            (cfg.emote_search, cfg.search_while_typing),
            (on, typing),
            "{word}: the file"
        );
    }
    // off leaves the child as the last word set it
    rows::apply(&mut a, "emote_search", "tab");
    rows::apply(&mut a, "emote_search", "off");
    assert_eq!((a.found.on, a.found.typing), (false, false));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn old_configs_with_the_child_keys_load_clean_and_read_as_the_merged_word() {
    let text = "community_mutes=on\ncommunity_mute_threshold=50\nsearch_while_typing=off\n";
    assert!(rows::bad_in(text).is_empty());
    let cfg = crate::config::parse(text);
    let mut a = app();
    (a.crowd.on, a.crowd.threshold) = (cfg.community_mutes, cfg.community_mute_threshold);
    (a.found.on, a.found.typing) = (cfg.emote_search, cfg.search_while_typing);
    assert_eq!(rows::current(&a, "community_mutes"), "50");
    assert_eq!(rows::current(&a, "emote_search"), "tab");
    // a number with its parent off is off, and the number waits
    let cfg = crate::config::parse("community_mute_threshold=100\nemote_search=off\n");
    (a.crowd.on, a.crowd.threshold) = (cfg.community_mutes, cfg.community_mute_threshold);
    (a.found.on, a.found.typing) = (cfg.emote_search, cfg.search_while_typing);
    assert_eq!(rows::current(&a, "community_mutes"), "off");
    assert_eq!(a.crowd.threshold, 100);
    assert_eq!(rows::current(&a, "emote_search"), "off");
    // a value the reader cannot take is marked on the merged row
    assert_eq!(
        rows::bad_in("community_mute_threshold=30\n"),
        [("community_mutes", "30".to_string())]
    );
    assert_eq!(
        rows::bad_in("search_while_typing=maybe\n"),
        [("emote_search", "maybe".to_string())]
    );
}

#[test]
fn the_time_row_shows_as_timestamps_and_a_search_for_clock_still_finds_it() {
    let mut a = app();
    press(&mut a, KeyCode::Char('s'));
    let all = screen(&a, 120, 90);
    assert!(all
        .iter()
        .any(|l| l.trim_start().starts_with("timestamps ")));
    assert!(!all.iter().any(|l| l.trim_start().starts_with("clock ")));
    for q in ["clock", "timestamps"] {
        assert!(super::visible(q).iter().any(|r| r.key == "clock"), "{q}");
    }
}

#[test]
fn the_longest_clock_word_keeps_every_description_in_line() {
    let mut a = app();
    rows::apply(&mut a, "clock", "12h+seconds");
    press(&mut a, KeyCode::Char('s'));
    let all = screen(&a, 200, 90);
    let at = |name: &str, desc: &str| {
        let l = all.iter().find(|l| l.contains(name)).expect(name);
        l.find(tr(desc)).unwrap_or_else(|| panic!("{name}: {l}"))
    };
    assert!(all.iter().any(|l| l.contains("12h+seconds")));
    assert_eq!(
        at("timestamps", "settings.d_clock"),
        at("zebra striping", "settings.d_zebra")
    );
}

const YT: [&str; 5] = [
    "event_yt_superchat",
    "event_yt_supersticker",
    "event_yt_membership",
    "event_yt_milestone",
    "event_yt_gifts",
];

fn yt_on(a: &App) -> Vec<bool> {
    YT.iter()
        .map(|k| {
            a.events
                .get(heatsync_core::events::Switch::of_key(k).unwrap())
        })
        .collect()
}

#[test]
fn the_five_youtube_rows_are_one_that_sets_all_five_keys() {
    for k in YT {
        assert!(rows::ROWS.iter().all(|r| r.key != k), "{k} has no row now");
    }
    assert_eq!(rows::ROWS.iter().filter(|r| r.key == "event_yt").count(), 1);
    let (mut a, dir) = saving();
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "event_yt");
    assert_eq!(rows::current(&a, "event_yt"), "on");
    assert_eq!(yt_on(&a), [true; 5]);
    press(&mut a, KeyCode::Enter);
    assert_eq!(rows::current(&a, "event_yt"), "off");
    assert_eq!(yt_on(&a), [false; 5], "every one of the five went off");
    // the five keep their own names in the file
    let text = file_in(&dir);
    for k in YT {
        assert!(text.contains(&format!("{k}=off\n")), "{k}: {text}");
    }
    press(&mut a, KeyCode::Enter);
    assert_eq!(yt_on(&a), [true; 5], "and every one came back");
    let cfg = crate::config::parse(&file_in(&dir));
    assert!(YT.iter().all(|k| cfg
        .events
        .get(heatsync_core::events::Switch::of_key(k).unwrap())));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn an_old_config_with_some_youtube_keys_off_loads_clean_and_the_row_says_mixed() {
    let (mut a, dir) = saving();
    let text = "event_yt_superchat=off\nevent_yt_gifts=off\n";
    assert!(rows::bad_in(text).is_empty());
    let cfg = crate::config::parse(text);
    a.events = cfg.events;
    assert_eq!(
        yt_on(&a),
        [false, true, true, true, false],
        "the file's own mix is kept"
    );
    assert_eq!(rows::current(&a, "event_yt"), "mixed");
    // an unreadable value on one of them is marked on the one row
    assert_eq!(
        rows::bad_in("event_yt_milestone=maybe\n"),
        [("event_yt", "maybe".to_string())]
    );
    // the first press from a mix is the first word, off; the next is on, all five
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "event_yt");
    press(&mut a, KeyCode::Enter);
    assert_eq!(yt_on(&a), [false; 5]);
    press(&mut a, KeyCode::Enter);
    assert_eq!(yt_on(&a), [true; 5]);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_youtube_row_reaches_the_account_under_the_five_wire_names() {
    use crate::hsauth::testkit::{client, Fake};
    let f = Fake::new(vec![Ok((200, serde_json::json!({"ok": true}))); 5]);
    let (mut a, dir) = saving();
    a.hs = Some(client(&f));
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "event_yt");
    press(&mut a, KeyCode::Enter);
    wait_calls(&mut a, &f, 5, false);
    let sent: Vec<_> = f.seen.lock().unwrap().iter().map(|s| s.3.clone()).collect();
    let want: Vec<_> = [
        "ytSuperchat",
        "ytSupersticker",
        "ytMembership",
        "ytMilestone",
        "ytGiftMemberships",
    ]
    .iter()
    .map(|o| Some(serde_json::json!({"patches": {"hermesEvents": {(*o): false}}})))
    .collect();
    assert_eq!(sent, want);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn every_row_has_words_a_description_and_a_known_section() {
    let mut names = std::collections::HashSet::new();
    for r in rows::ROWS {
        assert!(names.insert(r.key), "{} twice", r.key);
        assert!(r.section < rows::SECTIONS.len());
        assert!(!tr(r.desc).is_empty(), "{} has no description", r.key);
        if let Some(n) = r.note {
            assert!(!tr(n).is_empty());
        }
    }
    // rows of one section sit together, sections in order
    let order: Vec<usize> = rows::ROWS.iter().map(|r| r.section).collect();
    assert!(order.windows(2).all(|w| w[0] <= w[1]));
    for (page, name) in rows::SECTIONS {
        assert!(!tr(page).is_empty() && !tr(name).is_empty());
    }
}

#[test]
fn every_row_is_named_in_the_words_the_other_apps_use() {
    let said = |key: &str| tr(rows::ROWS.iter().find(|r| r.key == key).unwrap().label);
    assert_eq!(said("show_nsfw"), "show nsfw");
    assert_eq!(said("hide_cmds"), "hide !commands");
    assert_eq!(said("mention_title"), "flash when away");
    assert_eq!(said("mention_notify"), "desktop notifications");
    assert_eq!(said("tab_pos"), "tab position");
    assert_eq!(said("clock"), "timestamps");
    assert_eq!(said("event_sub"), "gift subs");
    assert_eq!(said("event_redeem"), "channel point redeems");
    assert_eq!(said("readable"), "fix dim usernames");
    assert_eq!(said("lang"), "language");
    // no two rows share a name, and none is empty
    let mut seen = std::collections::HashSet::new();
    for r in rows::ROWS {
        assert!(!tr(r.label).is_empty(), "{} has no name", r.key);
        assert!(
            seen.insert(tr(r.label)),
            "{} is named like another row",
            r.key
        );
    }
}

#[test]
fn the_screen_groups_rows_under_page_and_section_like_the_desktop_app() {
    let mut a = app();
    press(&mut a, KeyCode::Char('s'));
    let text = screen(&a, 120, 60).join("\n");
    assert!(text.contains("display \u{b7} theme"));
    assert!(text.contains("display \u{b7} chat messages"));
    // a row shows its name, not its config word
    assert!(text.contains("timestamps"));
    assert!(text.contains("first-message glow"));
    assert!(!text.contains("big_emote_lines"));
}

#[test]
fn the_filter_finds_a_row_by_the_name_it_shows_and_by_its_config_word() {
    assert_eq!(visible("nsfw").len(), 1);
    assert_eq!(visible("nsfw")[0].key, "show_nsfw");
    assert_eq!(visible("flash when away")[0].key, "mention_title");
    assert_eq!(visible("mention_title")[0].key, "mention_title");
    assert_eq!(visible("gift subs")[0].key, "event_sub");
    assert!(visible("event_sub").iter().any(|r| r.key == "event_sub"));
}

#[test]
fn slash_filters_by_name_enter_keeps_it_and_esc_clears_it() {
    let mut a = app();
    press(&mut a, KeyCode::Char('s'));
    type_keys(&mut a, "/hide");
    assert!(a.settings.typing);
    assert_eq!(visible(&a.settings.filter).len(), 4);
    // while typing, j and q are letters
    type_keys(&mut a, "jq");
    assert_eq!(a.mode, InputMode::Settings);
    assert!(visible(&a.settings.filter).is_empty());
    press(&mut a, KeyCode::Backspace);
    press(&mut a, KeyCode::Backspace);
    press(&mut a, KeyCode::Enter);
    assert!(!a.settings.typing);
    assert_eq!(on(&a), "hide_bots");
    press(&mut a, KeyCode::Char('j'));
    assert_eq!(on(&a), "hide_anon_posts");
    // esc clears the filter first, a second esc closes
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, InputMode::Settings);
    assert_eq!(visible(&a.settings.filter).len(), rows::ROWS.len());
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, InputMode::Normal);
    // a filter that matches nothing leaves a screen that still draws and keys that do nothing
    press(&mut a, KeyCode::Char('s'));
    type_keys(&mut a, "/zzz");
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Char('l'));
    let all = screen(&a, 80, 24).join("\n");
    assert!(all.contains("no match"), "{all}");
}

#[test]
fn a_synced_value_is_marked_and_a_local_change_is_marked_local() {
    let mut a = app();
    a.zebra = false;
    crate::acctset::apply(&mut a, vec![("zebra", 1)]);
    assert!(a.zebra);
    press(&mut a, KeyCode::Char('s'));
    let line = |a: &App| {
        screen(a, 100, 200)
            .into_iter()
            .find(|l| l.contains("zebra striping"))
            .unwrap()
    };
    assert!(line(&a).contains("(synced)"), "{}", line(&a));
    go_to(&mut a, "zebra");
    let fine = screen(&a, 100, 30).join("\n");
    assert!(fine.contains("from your heatsync account"), "{fine}");
    // turned off here, against the account: this machine's own call (the app is a demo, so nothing is
    // written, but the mark follows the running value)
    press(&mut a, KeyCode::Enter);
    assert!(!a.zebra);
    assert!(line(&a).contains("(local)"), "{}", line(&a));
    let fine = screen(&a, 100, 30).join("\n");
    assert!(fine.contains("heatsync.org is not changed"), "{fine}");
    // back to what the account says: it follows the account again
    press(&mut a, KeyCode::Enter);
    assert!(line(&a).contains("(synced)"));
    // a key the account does not carry never wears a mark
    let stamps = screen(&a, 100, 200)
        .into_iter()
        .find(|l| l.contains(tr("settings.l_emote_search")))
        .unwrap();
    assert!(!stamps.contains('('), "{stamps}");
}

#[test]
fn the_local_choice_is_written_in_full_so_the_account_cannot_move_it() {
    let (mut a, dir) = saving();
    a.zebra = false;
    crate::acctset::apply(&mut a, vec![("zebra", 1)]);
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "zebra");
    press(&mut a, KeyCode::Enter);
    assert!(!a.zebra);
    assert!(file_in(&dir).contains("zebra=off\n"), "{}", file_in(&dir));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_help_table_lists_the_key_and_says_what_it_does() {
    assert!(
        crate::keyhelp::NORMAL
            .iter()
            .any(|(k, d)| *k == "s" && !tr(d).is_empty()),
        "the ? list has a row for s"
    );
    let mut a = app();
    press(&mut a, KeyCode::Char('?'));
    let all = screen(&a, 80, 120).join("\n");
    assert!(all.contains(tr("keys.settings")), "{all}");
}

#[test]
fn it_draws_at_80x24_with_every_row_reachable_and_the_selection_in_view() {
    let mut a = app();
    press(&mut a, KeyCode::Char('s'));
    let top = screen(&a, 80, 24);
    assert_eq!(top.len(), 24);
    assert!(top[0].starts_with(" settings "), "{:?}", top[0]);
    assert!(top.iter().any(|l| l.contains("timestamps")));
    assert!(top[23].contains("esc"), "the footer: {:?}", top[23]);
    for l in &top {
        assert!(unicode_width::UnicodeWidthStr::width(l.as_str()) <= 80);
    }
    // walk to the end: each row, in turn, is on screen when it is selected
    for r in rows::ROWS {
        go_to(&mut a, r.key);
        let s = screen(&a, 80, 24);
        let name = tr(r.label);
        assert!(s.iter().any(|l| l.contains(name)), "{name} off screen");
    }
    // the walk ended on the last row, and it is the one on screen
    let last = tr(rows::ROWS.last().unwrap().label);
    assert!(screen(&a, 80, 24).iter().any(|l| l.contains(last)));
    // the selected row is the one in reverse video
    let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, &a)).unwrap();
    let b = t.backend().buffer();
    let reversed: Vec<u16> = (1..23)
        .filter(|&y| {
            b[(1, y)]
                .style()
                .add_modifier
                .contains(ratatui::style::Modifier::REVERSED)
        })
        .collect();
    assert_eq!(reversed.len(), 1, "one reversed row: {reversed:?}");
    let row: String = (0..80).map(|x| b[(x, reversed[0])].symbol()).collect();
    assert!(row.contains(last), "{row}");
}

#[test]
fn it_draws_at_every_size_and_scrolls_back_up_without_jumping() {
    let mut a = app();
    press(&mut a, KeyCode::Char('s'));
    for (w, h) in [
        (0, 0),
        (1, 1),
        (5, 3),
        (20, 4),
        (30, 6),
        (40, 10),
        (80, 24),
        (200, 60),
    ] {
        for key in ["g", "G", "j", "k"] {
            type_keys(&mut a, key);
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| crate::draw::ui(f, &a)).unwrap();
        }
    }
    // resizing while the cursor is far down keeps it visible
    go_to(&mut a, "mouse");
    for (w, h) in [(80, 24), (80, 10), (60, 8), (80, 24)] {
        let s = screen(&a, w, h);
        assert!(
            s.iter().any(|l| l.contains(tr("settings.l_mouse"))),
            "{w}x{h}: {s:?}"
        );
    }
    // moving up from the bottom of a long list does not move the list until the cursor reaches its top
    press(&mut a, KeyCode::Char('G'));
    let _ = screen(&a, 80, 12);
    let held = a.settings.top.get();
    press(&mut a, KeyCode::Char('k'));
    let _ = screen(&a, 80, 12);
    assert_eq!(a.settings.top.get(), held);
}

#[test]
fn language_names_cycle_through_auto_and_every_shipped_code() {
    let w = rows::words(rows::Kind::Lang);
    assert_eq!(w[0], "auto");
    assert_eq!(w.len(), heatsync_core::i18n::LOCALES.len() + 1);
    assert_eq!(rows::step(rows::Kind::Lang, "auto", 1, true), "ar");
    assert_eq!(rows::step(rows::Kind::Lang, "auto", -1, true), "zh_TW");
    assert_eq!(rows::step(rows::Kind::Lang, "auto", -1, false), "auto");
    // a code this version does not ship starts the walk from an end
    assert_eq!(rows::step(rows::Kind::Lang, "klingon", 1, true), "auto");
    assert_eq!(rows::step(rows::Kind::Lang, "klingon", -1, false), "zh_TW");
}

#[test]
fn the_notify_switch_says_the_tmux_hint_once_like_its_key() {
    let mut a = app();
    a.alerts.tmux = true;
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "mention_notify");
    press(&mut a, KeyCode::Enter);
    assert!(a.alerts.notify);
    assert_eq!(a.status.as_deref(), Some(tr("input.status_notify_tmux")));
}

#[test]
fn ctrl_chords_do_nothing_here() {
    let mut a = app();
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "zebra");
    let before = a.zebra;
    for c in ['j', 'q', ' ', 'l', 'h'] {
        crate::input::handle_key(
            &mut a,
            KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL),
        );
    }
    assert_eq!(
        (a.mode, a.zebra, on(&a)),
        (InputMode::Settings, before, "zebra")
    );
}

#[test]
fn a_save_stuck_on_the_disk_never_holds_a_key() {
    use std::time::Duration;
    let (mut a, dir) = saving();
    // the disk stops answering: every write under the settings folder waits
    let stuck = crate::saver::stall::disk(&dir);
    let t = Instant::now();
    press(&mut a, KeyCode::Char('t'));
    press(&mut a, KeyCode::Char('H'));
    press(&mut a, KeyCode::Char('t'));
    assert!(
        t.elapsed() < Duration::from_secs(2),
        "a key waited for the disk: {:?}",
        t.elapsed()
    );
    assert!(!a.stamps && a.twelve, "the keys still did their work");
    // the disk answers again: the last save lands, nothing is lost
    drop(stuck);
    assert!(file_in(&dir).contains("timestamp_format=12h"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_content_switch_moves_the_gate_and_reads_the_open_rooms_again_and_is_kept() {
    use heatsync_core::cw;
    let (mut a, dir) = saving();
    // this device already has the 18+ yes (the question has its own tests below)
    crate::adult::confirm().unwrap();
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "show_drugs");
    assert_eq!(rows::current(&a, "show_drugs"), "off");
    press(&mut a, KeyCode::Enter);
    let on = cw::shown() == cw::DRUGS;
    let said = a.status.clone();
    cw::set_shown(0);
    assert!(on, "the drugs switch is the drugs bit and no other");
    assert!(
        file_in(&dir).contains("show_drugs=on\n"),
        "{}",
        file_in(&dir)
    );
    assert!(
        said.is_some(),
        "the open rooms were asked again, or it says there are none"
    );
    std::fs::remove_dir_all(dir).ok();
}

/// the settings screen on the adult row `key`, cursor on it.
fn on_adult(key: &str) -> (App, std::path::PathBuf) {
    let (mut a, dir) = saving();
    heatsync_core::cw::set_shown(0);
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, key);
    (a, dir)
}

#[test]
fn turning_an_adult_category_on_asks_first_and_changes_nothing_until_a_yes() {
    use heatsync_core::cw;
    let (mut a, dir) = on_adult("show_nsfw");
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.status.as_deref(), Some(tr("adult.ask")));
    assert_eq!(rows::current(&a, "show_nsfw"), "off", "asked, not on");
    assert_eq!(cw::shown(), 0);
    assert!(!file_in(&dir).contains("show_nsfw"), "{}", file_in(&dir));
    assert!(!crate::adult::confirmed());
    // the yes: the switch goes on, is saved, and the device remembers it
    press(&mut a, KeyCode::Char('y'));
    assert_eq!(cw::shown(), cw::SEXUAL);
    assert!(
        file_in(&dir).contains("show_nsfw=on\n"),
        "{}",
        file_in(&dir)
    );
    assert!(crate::adult::confirmed());
    assert!(a.status.as_deref().unwrap().contains("show_nsfw"));
    // asked once: the next category goes straight on
    go_to(&mut a, "show_hate");
    press(&mut a, KeyCode::Enter);
    assert_eq!(cw::shown(), cw::SEXUAL | cw::HATE);
    cw::set_shown(0);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn any_other_answer_leaves_the_category_off_and_says_why() {
    use heatsync_core::cw;
    for no in [
        KeyCode::Char('n'),
        KeyCode::Esc,
        KeyCode::Enter,
        KeyCode::Char('Y'),
    ] {
        let (mut a, dir) = on_adult("show_violence");
        press(&mut a, KeyCode::Enter);
        press(&mut a, no);
        assert_eq!(a.status.as_deref(), Some(tr("adult.no")), "{no:?}");
        assert_eq!(rows::current(&a, "show_violence"), "off");
        assert_eq!(cw::shown(), 0);
        assert!(!crate::adult::confirmed());
        assert!(!file_in(&dir).contains("show_violence"));
        // the screen is still open and the question is gone: the next key is an ordinary key
        assert_eq!(a.mode, InputMode::Settings);
        assert!(a.settings.age_ask.is_none());
        std::fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn turning_a_category_off_never_asks() {
    use heatsync_core::cw;
    let (mut a, dir) = on_adult("show_drugs");
    crate::adult::confirm().unwrap();
    press(&mut a, KeyCode::Enter);
    assert_eq!(cw::shown(), cw::DRUGS);
    // the yes goes (a new device, a deleted file); an off still goes through with no question
    std::fs::remove_file(dir.join("age")).unwrap();
    press(&mut a, KeyCode::Enter);
    assert_eq!(cw::shown(), 0);
    assert!(a.settings.age_ask.is_none());
    assert_ne!(a.status.as_deref(), Some(tr("adult.ask")));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_content_line_in_the_config_without_the_yes_stays_off_and_says_how_to_confirm() {
    // from_config sets the process-wide switches (case folding, inventory, palette): one test at a time
    let _s = crate::conpal::SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    use heatsync_core::cw;
    let dir = crate::config::own_test_dir();
    let cfg = crate::config::parse("show_nsfw=on\nshow_hate=on\nshow_drugs=off\n");
    assert_eq!(
        cfg.show_content,
        cw::SEXUAL | cw::HATE,
        "the file says what it says"
    );
    let mut a = app();
    crate::wire::from_config(&mut a, &cfg, Default::default());
    assert_eq!(cw::shown(), 0, "no yes on this device: nothing draws");
    let line = a.status.clone().unwrap();
    assert!(
        line.contains("show_nsfw, show_hate") && line.contains("(s)"),
        "{line}"
    );
    // the yes on this device: the same file now shows them, and says nothing
    crate::adult::confirm().unwrap();
    let mut b = app();
    crate::wire::from_config(&mut b, &cfg, Default::default());
    assert_eq!(cw::shown(), cw::SEXUAL | cw::HATE);
    assert!(b.status.is_none());
    cw::set_shown(0);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_answer_keys_are_not_a_way_around_the_gate() {
    // a pasted `age=...` line in the config file is not the yes: only the gate's own file is
    let (mut a, dir) = on_adult("show_nsfw");
    std::fs::write(dir.join("config"), "age=18+\nshow_nsfw=on\n").unwrap();
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.status.as_deref(), Some(tr("adult.ask")));
    assert_eq!(heatsync_core::cw::shown(), 0);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn every_row_knows_its_default_and_it_is_the_accounts_default_too() {
    let none: Vec<_> = rows::ROWS
        .iter()
        .filter(|r| !reset::KEEP.contains(&r.key))
        .flat_map(rows::parts)
        .filter(|(key, kind)| reset::default_word(key, *kind).is_none())
        .map(|(key, _)| key)
        .collect();
    assert_eq!(none, Vec::<&str>::new(), "rows with no default word");
    for (key, _) in crate::acctset::MAP {
        let Some((_, kind)) = rows::ROWS
            .iter()
            .flat_map(rows::parts)
            .find(|(k, _)| k == key)
        else {
            continue;
        };
        let want = crate::acctset::word_of(key, crate::acctset::default_of(key));
        assert_eq!(reset::default_word(key, kind), Some(want), "{key}");
    }
}

#[test]
fn capital_r_asks_and_only_a_y_puts_every_row_back() {
    // the reset writes the process-wide switches back to their defaults
    let _s = crate::conpal::SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (mut a, dir) = saving();
    open(&mut a);
    let before = rows::current(&a, "zebra");
    rows::apply(&mut a, "zebra", if before == "on" { "off" } else { "on" });
    rows::apply(&mut a, "clock", "12h+seconds");
    rows::apply(&mut a, "event_yt", "off");
    press(&mut a, KeyCode::Char('R'));
    assert_eq!(a.status.as_deref(), Some(tr("settings.reset_ask")));
    press(&mut a, KeyCode::Char('n'));
    assert_eq!(a.status.as_deref(), Some(tr("settings.reset_no")));
    assert_eq!(rows::current(&a, "clock"), "12h+seconds");
    press(&mut a, KeyCode::Char('R'));
    press(&mut a, KeyCode::Char('y'));
    // every stored key of a merged row went back, not only the one the row names
    assert_eq!(rows::current(&a, "clock"), "off");
    assert!(!a.twelve && !a.stamp_seconds && !a.stamps);
    assert_eq!(yt_on(&a), [true; 5]);
    assert_eq!(rows::current(&a, "zebra"), "off");
    assert!(a
        .status
        .as_deref()
        .is_some_and(|s| s.ends_with("settings back to default")));
    assert!(!file_in(&dir).contains("timestamp_format=12h"));
    assert!(!file_in(&dir).contains("timestamp_seconds=on"));
}

#[test]
fn live_sort_heat_is_written_and_the_kept_live_list_is_asked_again() {
    let (mut a, dir) = saving();
    a.pick_cache = crate::picker::Cache(Some((Instant::now(), crate::picker::demo())));
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "live_sort");
    press(&mut a, KeyCode::Char('l'));
    assert!(a.live_heat);
    assert!(
        file_in(&dir).contains("live_sort=heat\n"),
        "{}",
        file_in(&dir)
    );
    assert!(
        a.pick_cache.fresh().is_none(),
        "the viewers list is not reused"
    );
    assert!(
        a.pick_cache.any().is_some(),
        "its rows stay on screen till the new answer"
    );
    std::fs::remove_dir_all(dir).ok();
}

/// wait until the account's write worker has made `calls` calls to the fake, and told the app what it had to say.
fn wait_calls(
    a: &mut App,
    f: &std::sync::Arc<crate::hsauth::testkit::Fake>,
    calls: usize,
    says: bool,
) {
    let end = Instant::now() + std::time::Duration::from_secs(3);
    while Instant::now() < end {
        crate::mutesync::drain(a);
        if f.seen.lock().unwrap().len() >= calls
            && (!says
                || a.status
                    .as_deref()
                    .is_some_and(|s| s.contains("your account")))
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    std::thread::sleep(std::time::Duration::from_millis(30));
    crate::mutesync::drain(a);
}

#[test]
fn a_toggle_on_the_screen_reaches_the_account_for_a_synced_key() {
    use crate::hsauth::testkit::{client, Fake};
    let f = Fake::new(vec![
        Ok((200, serde_json::json!({"ok": true}))),
        Ok((200, serde_json::json!({"ok": true}))),
        Ok((200, serde_json::json!({"ok": true}))),
    ]);
    let (mut a, dir) = saving();
    a.hs = Some(client(&f));
    a.zebra = false;
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "zebra");
    press(&mut a, KeyCode::Enter);
    go_to(&mut a, "event_raid");
    press(&mut a, KeyCode::Enter);
    // a switch only the terminal has goes nowhere
    go_to(&mut a, "mouse");
    press(&mut a, KeyCode::Enter);
    go_to(&mut a, "link_previews");
    press(&mut a, KeyCode::Enter);
    wait_calls(&mut a, &f, 3, false);
    let sent: Vec<_> = f
        .seen
        .lock()
        .unwrap()
        .iter()
        .map(|s| (s.0.clone(), s.1.replace("https://h.test", ""), s.3.clone()))
        .collect();
    assert_eq!(sent.len(), 3, "{sent:?}");
    for c in &sent {
        assert_eq!((c.0.as_str(), c.1.as_str()), ("PUT", "/api/cli/settings"));
    }
    assert_eq!(
        sent[0].2,
        Some(serde_json::json!({"patches": {"alternatingLines": true}}))
    );
    assert_eq!(
        sent[1].2,
        Some(serde_json::json!({"patches": {"hermesEvents": {"raid": false}}}))
    );
    assert_eq!(
        sent[2].2,
        Some(serde_json::json!({"patches": {"linkPreviewsEnabled": true}}))
    );
    assert!(a.zebra);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn signed_out_a_toggle_stays_local_and_says_only_what_it_set() {
    let (mut a, dir) = saving();
    assert!(a.hs.is_none());
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "zebra");
    press(&mut a, KeyCode::Enter);
    assert!(a.zebra);
    assert_eq!(a.status.as_deref(), Some("zebra striping: on"));
    std::thread::sleep(std::time::Duration::from_millis(50));
    crate::mutesync::drain(&mut a);
    assert_eq!(
        a.status.as_deref(),
        Some("zebra striping: on"),
        "no error, no account word"
    );
    assert!(file_in(&dir).contains("zebra=on\n"));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_write_the_account_refuses_says_so_in_plain_words_and_keeps_the_local_value() {
    use crate::hsauth::testkit::{client, Fake};
    let f = Fake::new(vec![Ok((
        400,
        serde_json::json!({"error": "not a value that setting takes"}),
    ))]);
    let (mut a, dir) = saving();
    a.hs = Some(client(&f));
    press(&mut a, KeyCode::Char('s'));
    go_to(&mut a, "zebra");
    press(&mut a, KeyCode::Enter);
    wait_calls(&mut a, &f, 1, true);
    let said = a.status.clone().unwrap_or_default();
    assert!(
        said.starts_with("kept on this machine, your account did not take it"),
        "{said}"
    );
    assert!(a.zebra, "the value set here stays");
    assert!(file_in(&dir).contains("zebra=on\n"), "and so does the file");
    std::fs::remove_dir_all(dir).ok();
}

// the settings row itself: flipping it on the s screen reaches the terminal (a row's word goes through `apply`)
#[test]
fn the_settings_row_flips_it_live() {
    let mut a = app();
    a.mouse = false;
    a.mouse_pref = false;
    crate::mouse::WROTE.with(|w| w.borrow_mut().clear());
    // the test environment's own TERM decides whether it can; the row's own work is to set the preference and follow
    rows::apply(&mut a, "mouse", "on");
    assert!(a.mouse_pref);
    rows::apply(&mut a, "mouse", "off");
    assert!(!a.mouse_pref && !a.mouse);
}
