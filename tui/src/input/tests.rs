//! tests for the files beside this one: the alt keys, sending, held lines, the demo, mod commands, fan-out.

use super::modrun::{last_id_of, row_room, run_mod_from, run_mod_in};
use super::*;
use crate::{modcmd, net};
use heatsync_core::{Message, Platform};

mod alt_tests {
    use super::*;
    use crossterm::event::KeyEvent;

    #[test]
    fn a_w_d_typed_where_text_goes_type_the_letter_and_flip_nothing() {
        use crate::app::InputMode as M;
        use heatsync_core::Platform;
        for (n, mode) in [
            M::Insert,
            M::Manage,
            M::SlotPick,
            M::SlotEdit(crate::app::Slot::Of(Platform::Twitch)),
            M::Pick,
            M::Cursor,
            M::Emotes,
            M::Keys(0),
            M::Settings,
        ]
        .into_iter()
        .enumerate()
        {
            // a fresh app per key: a mode with nothing behind it (no picker open) falls back to
            // normal on its first key, and the next letter would then be a real setting key
            for c in ['A', 'W', 'D'] {
                let mut a = crate::special::tests::app();
                let before = (a.alerts.bell, a.alerts.title, a.alerts.notify);
                a.mode = mode;
                handle_key(&mut a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT));
                assert_eq!(
                    (a.alerts.bell, a.alerts.title, a.alerts.notify),
                    before,
                    "mode #{n} key {c}"
                );
            }
        }
        for mode in [
            M::Insert,
            M::SlotEdit(crate::app::Slot::Of(Platform::Twitch)),
        ] {
            let mut a = crate::special::tests::app();
            a.mode = mode;
            for c in ['A', 'W', 'D'] {
                handle_key(&mut a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT));
            }
            let typed = if mode == M::Insert {
                a.line.text()
            } else {
                a.input.clone()
            };
            assert_eq!(typed, "AWD", "typed into the box");
        }
        // an open emote list closes and types, it does not toggle
        let mut a = crate::special::tests::app();
        a.mode = M::Insert;
        a.tab_list = true;
        for c in "ab".chars() {
            handle_key(&mut a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        handle_key(&mut a, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        let before = (a.alerts.bell, a.alerts.title, a.alerts.notify);
        handle_key(
            &mut a,
            KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT),
        );
        assert_eq!((a.alerts.bell, a.alerts.title, a.alerts.notify), before);
    }

    /// an app in cursor mode on a line that says `text`.
    fn cursor_on(text: &str) -> App {
        let mut a = crate::special::tests::app();
        a.channels[0].record(
            Message {
                platform: Platform::Twitch,
                user: "amy".into(),
                text: text.into(),
                color: None,
                badges: Vec::new(),
                id: None,
                gone: None,
                reply_to: None,
                note: None,
                extra: Default::default(),
                emotes: None,
                tags: Vec::new(),
                heat: 0.0,
                uid: None,
            },
            0,
        );
        a.mode = InputMode::Cursor;
        a.cursor = scroll::abs_of(a.channels[0].seq, 1, 0);
        a
    }

    fn key(a: &mut App, c: KeyCode) {
        handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
    }

    fn rows(a: &App) -> Vec<String> {
        a.tab_pick
            .as_ref()
            .map(|p| {
                p.lines(200)
                    .iter()
                    .map(|l| l.spans[0].content.to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn o_on_a_line_with_no_link_says_so_and_opens_nothing() {
        let mut a = cursor_on("hello chat, no links here");
        key(&mut a, KeyCode::Char('o'));
        assert_eq!(a.status.as_deref(), Some("no link on this line"));
        assert!(a.tab_pick.is_none());
        assert!(crate::openurl::opened().is_empty());
    }

    #[test]
    fn o_lists_the_host_first_and_enter_opens_only_what_was_picked() {
        let mut a = cursor_on("look https://heatsync.org/emotes and also kick.com/x_7 ok");
        key(&mut a, KeyCode::Char('o'));
        let r = rows(&a);
        assert_eq!(r.len(), 2, "{r:?}");
        assert!(
            r[0].starts_with(" heatsync.org  https://heatsync.org/emotes"),
            "{r:?}"
        );
        assert!(r[1].starts_with(" kick.com  https://kick.com/x_7"), "{r:?}");
        assert!(crate::openurl::opened().is_empty(), "listing opens nothing");
        key(&mut a, KeyCode::Char('j'));
        key(&mut a, KeyCode::Enter);
        assert_eq!(crate::openurl::opened(), ["https://kick.com/x_7"]);
        assert_eq!(a.status.as_deref(), Some("opening kick.com"));
        assert!(a.tab_pick.is_none());
        assert!(a.mode == InputMode::Cursor, "the cursor stays where it was");
    }

    #[test]
    fn esc_closes_the_list_without_opening_and_the_keys_belong_to_it_meanwhile() {
        let mut a = cursor_on("https://a.com/x");
        key(&mut a, KeyCode::Char('o'));
        assert!(a.tab_pick.is_some());
        key(&mut a, KeyCode::Char('d')); // the cursor's delete is not reachable while the list is up
        key(&mut a, KeyCode::Esc);
        assert!(a.tab_pick.is_none());
        assert!(crate::openurl::opened().is_empty());
        assert!(a.mode == InputMode::Cursor);
    }

    #[test]
    fn f_in_the_cursor_follows_the_sender_and_typing_or_holding_an_f_never_does() {
        use crate::hsauth::testkit::{client, Fake};
        use crossterm::event::{KeyEventKind, KeyEventState};
        let f = Fake::new(vec![Ok((200, serde_json::json!({})))]);
        let live = |a: &mut App| {
            a.feed = crate::app::Feed::Live {
                rx: std::sync::mpsc::channel().1,
                start: std::time::Instant::now(),
                connected: true,
            };
            a.hs = Some(client(&f));
        };
        let mut a = cursor_on("hi");
        live(&mut a);
        // a line with no id: said, no call
        key(&mut a, KeyCode::Char('f'));
        assert_eq!(a.status.as_deref(), Some(tr("input.follow_noid")));
        assert!(f.seen.lock().unwrap().is_empty());
        // typing: the f is a letter
        a.mode = InputMode::Insert;
        key(&mut a, KeyCode::Char('f'));
        assert_eq!(a.line.text(), "f");
        assert!(f.seen.lock().unwrap().is_empty());
        // a line that carries an id; a held key (repeat) sends nothing, the press does
        let mut b = cursor_on("hi");
        b.channels[0].messages[0].uid = Some("77".into());
        live(&mut b);
        let rep = KeyEvent {
            code: KeyCode::Char('f'),
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Repeat,
            state: KeyEventState::NONE,
        };
        handle_key(&mut b, rep);
        assert!(f.seen.lock().unwrap().is_empty(), "a repeat never follows");
        key(&mut b, KeyCode::Char('f'));
        let m = b
            .special
            .social_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("answered");
        assert!(
            matches!(m, crate::social::Msg::Followed { say, .. } if say == "following amy · undo: /unfollow amy")
        );
        let seen = f.seen.lock().unwrap();
        assert_eq!(
            (seen[0].0.as_str(), seen[0].1.as_str()),
            ("POST", "https://h.test/api/cli/follow/77")
        );
    }

    #[test]
    fn an_opener_that_failed_replaces_the_opening_line() {
        let mut a = cursor_on("https://a.com/x");
        (a.open_tx, a.open_rx) = std::sync::mpsc::channel();
        key(&mut a, KeyCode::Char('o'));
        key(&mut a, KeyCode::Enter);
        assert_eq!(a.status.as_deref(), Some("opening a.com"));
        drain_open_fails(&mut a);
        assert_eq!(
            a.status.as_deref(),
            Some("opening a.com"),
            "success changes nothing"
        );
        a.open_tx
            .send("xdg-open did not open the link".into())
            .unwrap();
        drain_open_fails(&mut a);
        assert_eq!(a.status.as_deref(), Some("xdg-open did not open the link"));
    }

    #[test]
    fn a_link_wrapped_over_several_rows_still_opens_whole() {
        let long = format!("https://example.com/{}", "a".repeat(300));
        let mut a = cursor_on(&format!("see {long} now"));
        key(&mut a, KeyCode::Char('o'));
        key(&mut a, KeyCode::Enter);
        assert_eq!(crate::openurl::opened(), [long]);
    }

    #[test]
    fn a_lookalike_host_is_never_listed_as_the_real_one() {
        let mut a = cursor_on("https://\u{0430}pple.com/login");
        key(&mut a, KeyCode::Char('o'));
        for r in rows(&a) {
            assert!(!r.contains("apple.com") || r.contains("xn--"), "{r:?}");
        }
        if a.tab_pick.is_some() {
            assert!(rows(&a)[0].starts_with(" xn--"), "{:?}", rows(&a));
        } else {
            // refused: said in words, nothing to open
            assert_eq!(
                a.status.as_deref(),
                Some("that link's host has letters from another alphabet, so it isn't opened")
            );
        }
        assert!(crate::openurl::opened().is_empty());
    }

    #[test]
    fn a_hostile_link_is_refused_in_plain_words_and_never_opened() {
        for text in [
            "https://a.com/\u{9c}x",
            "https://a.com/\x1b]0;x\x07",
            "https://",
        ] {
            let mut a = cursor_on(text);
            key(&mut a, KeyCode::Char('o'));
            assert!(a.tab_pick.is_none(), "{text:?}");
            assert!(crate::openurl::opened().is_empty(), "{text:?}");
        }
        let mut a = cursor_on("https://a.com/\u{9c}x");
        key(&mut a, KeyCode::Char('o'));
        assert_eq!(
            a.status.as_deref(),
            Some("not a web link, only http and https open")
        );
        // the opener refuses on its own too, whatever reaches it
        assert!(
            crate::openurl::open("javascript:alert(1)", &std::sync::mpsc::channel().0).is_err()
        );
        assert!(crate::openurl::open("file:///etc/passwd", &std::sync::mpsc::channel().0).is_err());
        assert!(crate::openurl::opened().is_empty());
    }

    #[test]
    fn h_flips_the_clock_between_24h_and_12h_and_says_which() {
        let mut a = crate::special::tests::app();
        let h = || KeyEvent::new(KeyCode::Char('H'), KeyModifiers::SHIFT);
        assert!(!a.twelve, "24h by default, like the site");
        handle_key(&mut a, h());
        assert!(a.twelve);
        assert_eq!(a.status.as_deref(), Some("clock: 12h"));
        handle_key(&mut a, h());
        assert!(!a.twelve);
        assert_eq!(a.status.as_deref(), Some("clock: 24h"));
    }

    #[test]
    fn a_w_d_set_the_ping_bell_title_and_notification_and_say_which() {
        use crate::alert::Bell;
        let mut a = crate::special::tests::app();
        let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT);
        a.alerts.tmux = false;
        assert_eq!(a.alerts.bell, Bell::Off, "silent by default");
        assert!(a.alerts.title && !a.alerts.notify, "notify is opt-in");
        handle_key(&mut a, key('A'));
        assert_eq!(a.alerts.bell, Bell::Away);
        handle_key(&mut a, key('A'));
        assert_eq!(a.alerts.bell, Bell::Always);
        assert_eq!(a.status.as_deref(), Some("ping bell always on"));
        handle_key(&mut a, key('A'));
        assert_eq!(a.alerts.bell, Bell::Off);
        handle_key(&mut a, key('W'));
        assert!(!a.alerts.title);
        handle_key(&mut a, key('D'));
        assert!(a.alerts.notify);
        assert_eq!(a.status.as_deref(), Some("ping notifications on"));
    }

    #[test]
    fn d_inside_tmux_says_once_that_tmux_needs_passthrough() {
        let mut a = crate::special::tests::app();
        a.alerts.tmux = true;
        let d = || KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT);
        handle_key(&mut a, d());
        assert!(a.alerts.notify);
        assert!(a
            .status
            .as_deref()
            .unwrap()
            .contains("allow-passthrough on"));
        handle_key(&mut a, d());
        handle_key(&mut a, d());
        assert_eq!(
            a.status.as_deref(),
            Some("ping notifications on"),
            "only the first time"
        );
    }

    #[test]
    fn e_turns_personal_emotes_off_and_on_and_says_which() {
        let mut a = crate::special::tests::app();
        assert!(a.personal.on(), "on by default, like the desktop");
        let e = KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT);
        handle_key(&mut a, e);
        assert!(!a.personal.on());
        assert_eq!(a.status.as_deref(), Some(tr("input.status_personal_off")));
        handle_key(&mut a, e);
        assert!(a.personal.on());
        assert_eq!(a.status.as_deref(), Some(tr("input.status_personal_on")));
    }

    #[test]
    fn b_turns_big_emote_lines_off_and_on_and_says_which() {
        let mut a = crate::special::tests::app();
        assert!(!a.big_lines, "off by default");
        let b = KeyEvent::new(KeyCode::Char('B'), KeyModifiers::SHIFT);
        handle_key(&mut a, b);
        assert!(a.big_lines);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_big_on")));
        handle_key(&mut a, b);
        assert!(!a.big_lines);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_big_off")));
    }

    #[test]
    fn alt_digits_map_to_tab_indexes_and_plain_digits_do_not() {
        let alt = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
        assert_eq!(alt_tab_index(&alt('1')), Some(0));
        assert_eq!(alt_tab_index(&alt('9')), Some(8));
        assert_eq!(alt_tab_index(&alt('0')), None);
        assert_eq!(alt_tab_index(&alt('a')), None);
        let plain = KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE);
        assert_eq!(alt_tab_index(&plain), None);
    }
}

mod send_tests {
    use super::*;
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::json;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::{Duration, Instant};
    const ROWS_MAX: usize = crate::tablist::ROWS;

    /// a live-mode app: tab 0 twitch x_7, 1 kick ex_p5, 2 youtube vid1, with the
    /// relay's outbound queue in hand to count what leaves.
    fn app() -> (App, Receiver<net::Outbound>) {
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.channels
            .push(heatsync_core::Channel::new("vid1", Platform::Youtube, 50));
        a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
        let (tx, rx) = channel();
        a.out = Some(tx);
        (a, rx)
    }

    fn type_line(a: &mut App, text: &str) {
        a.mode = InputMode::Insert;
        for c in text.chars() {
            handle_key(
                a,
                crossterm::event::KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
            );
        }
        handle_key(
            a,
            crossterm::event::KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
    }

    #[test]
    fn feedback_opens_the_board() {
        let (mut a, _rx) = app();
        type_line(&mut a, "/feedback");
        assert_eq!(
            crate::openurl::opened().last().map(String::as_str),
            Some("https://heatsync.org/feedback")
        );
        assert_eq!(a.line.text(), "", "the command is taken, not sent");
    }

    #[test]
    fn a_multi_line_paste_lands_in_the_box_and_sends_nothing() {
        let (mut a, rx) = app();
        a.mode = InputMode::Insert;
        a.line.replace_range(0, 0, "hi ");
        paste(&mut a, "line one\r\nline two\n\tthree\u{7}\n");
        assert_eq!(a.line.text(), "hi line one line two three ");
        assert_eq!(a.mode, InputMode::Insert);
        assert!(rx.try_recv().is_err(), "a paste never sends");
        assert!(a.completion.is_none(), "a tab in a paste is no completion");
        // the cursor is after what was pasted, so typing goes on from there
        paste(&mut a, "x");
        assert!(a.line.text().ends_with("three x"));
    }

    #[test]
    fn a_channel_address_pasted_into_the_o_box_lands_in_its_filter() {
        let mut a = crate::special::tests::app();
        a.mode = InputMode::Pick;
        a.picker = Some(crate::picker::Picker::new(None, false));
        paste(&mut a, " https://www.twitch.tv/x_7\n");
        assert_eq!(
            a.picker.as_ref().unwrap().filter,
            "https://www.twitch.tv/x_7"
        );
    }

    #[test]
    fn a_channel_address_pasted_over_a_name_being_renamed_replaces_it() {
        let mut a = crate::special::tests::app();
        a.mode = InputMode::SlotEdit(crate::app::Slot::Of(heatsync_core::Platform::Twitch));
        a.input = "x_7".into();
        paste(&mut a, "https://www.twitch.tv/f_one1\n");
        assert_eq!(a.input, "https://www.twitch.tv/f_one1");
        paste(&mut a, "x");
        assert_eq!(a.input, "https://www.twitch.tv/f_one1x", "a word adds on");
    }

    #[test]
    fn a_paste_where_there_is_no_text_box_does_nothing() {
        let (mut a, rx) = app();
        let n = a.channels.len();
        a.mode = InputMode::Normal;
        paste(&mut a, "x\nq\ndd\nQ");
        assert_eq!(a.channels.len(), n, "no key in it was read as a command");
        assert_eq!(a.mode, InputMode::Normal);
        assert!(a.line.is_empty());
        assert!(rx.try_recv().is_err());
        a.mode = InputMode::Search;
        paste(&mut a, "foo\nbar");
        assert_eq!(a.search.query, "foo bar");
    }

    #[test]
    fn a_huge_paste_is_cut_at_the_cap() {
        let (mut a, _rx) = app();
        a.mode = InputMode::Insert;
        paste(&mut a, &"a".repeat(PASTE_MAX * 3));
        assert_eq!(a.line.text().chars().count(), PASTE_MAX);
    }

    fn chord(a: &mut App, c: char, m: KeyModifiers) -> Flow {
        handle_key(a, crossterm::event::KeyEvent::new(KeyCode::Char(c), m))
    }

    /// the key list is the truth: ctrl-u and ctrl-d are listed, ctrl or alt on any other letter is not a
    /// binding, so it does nothing (ctrl-x used to close the tab, ctrl-q to quit, ctrl-l to flip the list).
    #[test]
    fn a_letter_with_ctrl_or_alt_is_not_the_plain_key() {
        let (mut a, _rx) = app();
        a.mode = InputMode::Normal;
        let n = a.channels.len();
        let (stamps, list, counter) = (a.stamps, a.tab_list, a.tab_counter);
        for m in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            // (ctrl+/ is the key list's chord, like f1: tested apart)
            for c in "xlqtoamvQSLETHBAWD#?npPgG ".chars() {
                assert!(chord(&mut a, c, m) == Flow::Continue, "{c} with {m:?}");
                assert_eq!(a.mode, InputMode::Normal, "{c} with {m:?} changed the mode");
            }
        }
        assert_eq!(a.channels.len(), n, "ctrl-x did not close a tab");
        assert_eq!((a.stamps, a.tab_list), (stamps, list));
        assert!(a.tab_counter == counter);
        assert!(!a.paused);
        // the plain keys still work, and so do the two listed with ctrl
        chord(&mut a, 'L', KeyModifiers::SHIFT);
        assert_ne!(a.tab_list, list, "shift is just a capital");
        assert!(chord(&mut a, 'q', KeyModifiers::NONE) == Flow::Quit);
        let at = a.focus;
        chord(&mut a, 'd', KeyModifiers::CONTROL);
        chord(&mut a, 'u', KeyModifiers::CONTROL);
        assert_eq!(a.focus, at, "half pages scroll, they do not change tabs");
        assert_eq!(a.mode, InputMode::Normal);
    }

    /// while a line is typed the shell's keys edit it: ctrl-w a word, ctrl-u to the start (it scrolls
    /// only outside the box), up brings back the last line sent, and AltGr's ctrl+alt types its character.
    #[test]
    fn the_message_box_takes_the_shells_keys_while_typing() {
        let (mut a, _rx) = app();
        type_line(&mut a, "one two");
        chord(&mut a, 'w', KeyModifiers::CONTROL);
        assert_eq!(a.line.text(), "one ");
        chord(&mut a, '@', KeyModifiers::CONTROL | KeyModifiers::ALT);
        assert_eq!(a.line.text(), "one @");
        let at = a.channels[a.focus].view;
        chord(&mut a, 'u', KeyModifiers::CONTROL);
        assert_eq!(a.line.text(), "");
        assert_eq!(a.channels[a.focus].view, at, "nothing scrolled");
        assert_eq!(a.mode, InputMode::Insert);
        a.line.set_history(["sent before".to_string()]);
        handle_key(
            &mut a,
            crossterm::event::KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
        );
        assert_eq!(a.line.text(), "sent before");
    }

    /// windows reports AltGr as ctrl+alt: a character typed that way is still typed.
    #[test]
    fn altgr_still_types_the_character() {
        let (mut a, _rx) = app();
        a.mode = InputMode::Normal;
        let before = a.tab_counter;
        chord(&mut a, '#', KeyModifiers::CONTROL | KeyModifiers::ALT);
        assert!(a.tab_counter != before);
    }

    /// a test never touches the person's real settings folder: a sent line is kept in the test folder
    /// (a live app) or not at all (the demo), and the real history file is byte for byte what it was.
    #[test]
    fn sending_a_line_never_reaches_the_real_config_folder() {
        let real = std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join(".config/heatsync/history"));
        let before = real.as_ref().map(|p| std::fs::read(p).ok());
        let test_dir = crate::config::dir().expect("a folder");
        assert!(
            test_dir.starts_with(std::env::temp_dir()),
            "tests keep their files in a throwaway folder, not {test_dir:?}"
        );
        let hist = test_dir.join("history");

        // other tests save their own history into the same test folder while this one runs, so the
        // file is read for this test's own line, never for whether it exists
        // (and saves are written by their own thread: read once it has written what it was given)
        let holds = |w: &str| {
            crate::saver::flush();
            std::fs::read_to_string(&hist).is_ok_and(|t| t.contains(w))
        };
        let mut mock = crate::special::tests::app();
        assert!(matches!(mock.feed, Feed::Mock(_)));
        // the line a live app keeps, below; no other test types it
        type_line(&mut mock, "/help me");
        assert!(!holds("/help me"), "the demo keeps no history");

        // a parallel save can replace the file between this save and the read: a few tries. a line
        // the same as the last one is not recorded again and saves nothing, so another comes first
        let (mut live, _rx) = app();
        let kept = (0..20).any(|_| {
            type_line(&mut live, "/help help");
            type_line(&mut live, "/help me");
            holds("/help me")
        });
        assert!(kept, "a live app keeps its history in the test folder");

        if let Some(p) = &real {
            assert_eq!(&std::fs::read(p).ok(), before.as_ref().unwrap());
        }
    }

    /// the user types `text` and hits enter `n` times (a held or double-tapped key).
    fn enter(a: &mut App, text: &str, n: usize) {
        a.line.replace_range(0, 0, text);
        for _ in 0..n {
            send_focused(a);
        }
    }

    fn chats(rx: &Receiver<net::Outbound>) -> Vec<(Platform, String, String)> {
        rx.try_iter()
            .filter_map(|o| match o {
                net::Outbound::Chat {
                    platform,
                    channel,
                    text,
                    ..
                } => Some((platform, channel, text)),
                _ => None,
            })
            .collect()
    }

    fn em7(n: &str) -> heatsync_core::emote::Emote {
        heatsync_core::emote::Emote {
            name: n.into(),
            url: format!("https://cdn/{n}.webp"),
            provider: "7tv".into(),
            id: n.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    /// tab `i` knows PogU (room) and PogChamp / MegaPog (globals); the saver is a
    /// channel in hand.
    fn pog_app(
        i: usize,
    ) -> (
        App,
        Receiver<crate::usagestore::Uses>,
        Receiver<net::Outbound>,
    ) {
        use heatsync_core::emote::EmoteSet;
        let (mut a, rx) = app();
        a.focus = i;
        let mut set = EmoteSet::from_list([em7("PogU")]);
        set.merge(EmoteSet::from_global_list([
            em7("PogChamp"),
            em7("MegaPog"),
        ]));
        a.emotes[i] = set.into();
        let (tx, saved) = channel();
        a.usage_tx = tx;
        a.mode = InputMode::Insert;
        // kick goes out over the relay, which takes chat only on a socket signed in with HEATSYNC_TOKEN
        a.special.web_token = true;
        (a, saved, rx)
    }

    fn walk(a: &mut App) -> String {
        a.line
            .replace_range(0, a.line.text().chars().count(), "pog");
        a.completion = None;
        complete_step(a, 1);
        let out = a.line.text();
        a.line.replace_range(0, out.chars().count(), "");
        // the name tab put in the box; the space after it has its own tests
        out.trim_end().to_string()
    }

    fn xmas_app() -> App {
        let (mut a, _saved, _rx) = pog_app(0);
        a.emotes[0] = heatsync_core::emote::EmoteSet::from_list([
            em7("PogU"),
            em7("PogXmas"),
            em7("PogMega"),
        ])
        .into();
        a.mode = InputMode::Normal;
        a
    }

    fn typed_tab(a: &mut App) -> String {
        a.mode = InputMode::Insert;
        a.line
            .replace_range(0, a.line.text().chars().count(), "pog");
        a.completion = None;
        press(a, KeyCode::Tab, KeyModifiers::NONE);
        a.line.text().trim_end().to_string()
    }

    #[test]
    fn the_holiday_command_turns_it_on_and_off_and_says_which() {
        let mut a = xmas_app();
        a.mode = InputMode::Insert;
        assert!(!a.holiday_first, "off by default");
        typed(&mut a, "/holiday");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.holiday_first);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_holiday_on")));
        typed(&mut a, "/holiday");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(!a.holiday_first);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_holiday_off")));
        press(&mut a, KeyCode::Char('O'), KeyModifiers::SHIFT);
        assert!(!a.holiday_first, "no key of its own");
    }

    // tab reads the pins like the picker and the site: a pinned name leads the names around it (the
    // room's own emotes still go first), in the walk and in the list
    #[test]
    fn tab_puts_a_pinned_favorite_ahead_of_the_names_around_it() {
        use heatsync_core::emote::EmoteSet;
        let (mut a, _saved, _rx) = pog_app(0);
        let mut set = EmoteSet::from_list([em7("PogU")]);
        set.merge(EmoteSet::from_global_list([em7("PogChamp"), em7("PogZed")]));
        a.emotes[0] = set.into();
        let second = |a: &mut App| {
            a.line
                .replace_range(0, a.line.text().chars().count(), "pog");
            a.completion = None;
            complete_step(a, 1);
            complete_step(a, 1);
            a.line.text().trim_end().to_string()
        };
        assert_eq!(second(&mut a), "PogZed", "unpinned: the shorter name first");
        a.shelf.favs.toggle(&em7("PogChamp"), 1, false);
        assert_eq!(second(&mut a), "PogChamp", "pinned: the pin leads");
        a.tab_list = true;
        a.line
            .replace_range(0, a.line.text().chars().count(), "pog");
        assert!(open_tab_list(&mut a));
        let names = a.tab_pick.as_ref().unwrap().emote_names().to_vec();
        assert_eq!(names, ["PogU", "PogChamp", "PogZed"]);
    }

    #[test]
    fn tab_leads_a_christmas_emote_only_with_the_setting_on_in_december() {
        let mut a = xmas_app();
        a.month = || 12;
        assert_eq!(typed_tab(&mut a), "PogU", "setting off: the usual first");
        let mut a = xmas_app();
        a.holiday_first = true;
        a.month = || 12;
        assert_eq!(
            typed_tab(&mut a),
            "PogXmas",
            "on in december: christmas leads"
        );
        let mut a = xmas_app();
        a.holiday_first = true;
        a.month = || 6;
        assert_eq!(typed_tab(&mut a), "PogU", "on in june: nothing changes");
    }

    #[test]
    fn a_tabbed_emote_is_followed_by_one_space_and_the_walk_keeps_it() {
        let (mut a, _saved, _rx) = pog_app(0);
        keys(&mut a, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "PogU ", "the next word is typed at once");
        assert_eq!(a.line.cursor(), 5, "the cursor is past the space");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        let second = a.line.text();
        assert_ne!(second, "PogU ", "tab walks on");
        assert!(
            second.ends_with(' ') && !second.ends_with("  ") && !second.trim_end().contains(' '),
            "one name, one space: {second:?}"
        );
        assert_eq!(a.line.cursor(), second.chars().count());
        press(&mut a, KeyCode::BackTab, KeyModifiers::SHIFT);
        assert_eq!(a.line.text(), "PogU ", "back on the first, still one space");
        keys(&mut a, "gg");
        assert_eq!(a.line.text(), "PogU gg");
    }

    #[test]
    fn a_tabbed_emote_in_front_of_a_space_does_not_double_it() {
        let (mut a, _saved, _rx) = pog_app(0);
        a.line.replace_range(0, 0, " hello");
        a.line.replace_range(0, 0, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "PogU hello");
        assert_eq!(a.line.cursor(), 5, "past the space that was there");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert!(a.line.text().ends_with(" hello") && !a.line.text().contains("  "));
    }

    #[test]
    fn a_pick_from_the_emote_list_is_followed_by_a_space_too() {
        let (mut a, _saved, _rx) = pog_app(0);
        keys(&mut a, ":pogu");
        assert!(a.tab_pick.as_ref().is_some_and(|p| p.is_colon()));
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "PogU ");
        assert_eq!(a.line.cursor(), 5);
    }

    #[test]
    fn what_you_send_leads_tab_next_time_and_is_saved_off_the_ui_thread() {
        // kick tab, ext relay: a send that goes out
        let (mut a, saved, _rx) = pog_app(1);
        assert_eq!(walk(&mut a), "PogU");
        enter(&mut a, "gg PogChamp", 1);
        let got = saved.try_recv().expect("a send goes to the saver");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "7tv:PogChamp");
        // now it starts with what they typed, so it leads the room
        assert_eq!(walk(&mut a), "PogChamp");
        // a line with no emote in it saves nothing
        enter(&mut a, "hello there", 1);
        assert!(saved.try_recv().is_err());
    }

    #[test]
    fn a_refused_send_counts_nothing_and_a_retry_counts_once() {
        // twitch tab, no login and no sender: every Enter is refused, the line stays
        let (mut a, saved, _rx) = pog_app(0);
        enter(&mut a, "PogChamp PogChamp PogChamp", 3);
        assert!(saved.try_recv().is_err(), "a refusal is not a use");
        assert!(a.usage.is_empty());
        assert_eq!(walk_score(&a), 0.0);
        // the login arrives; the same line goes out on the next Enter
        let (ttx, _trx) = channel();
        a.twitch_tx = Some(ttx);
        enter(&mut a, "", 1);
        let got = saved.try_recv().expect("the send that went");
        // three of one word are one picture, once
        assert_eq!(got.len(), 1);
        assert!(near(walk_score(&a), 1.0), "{}", walk_score(&a));
        assert!(saved.try_recv().is_err());
    }

    fn walk_score(a: &App) -> f64 {
        a.usage.score("7tv:PogChamp", crate::clock::now_secs())
    }

    /// one use reads as one. a use fades by the second, so a test that crosses a second between the
    /// send and the read sees a hair under 1.0 (seen on macos): near enough is one, never zero or two.
    fn near(score: f64, want: f64) -> bool {
        (score - want).abs() < 1e-3
    }

    #[test]
    fn a_heatsync_send_counts_when_the_server_took_it_and_not_when_it_refused() {
        use crate::hsauth::testkit::{client as fake_client, Fake};
        use serde_json::json;
        for (ok, want) in [(true, 1.0), (false, 0.0)] {
            let reply = if ok {
                Ok((200, json!({"success": true})))
            } else {
                Ok((403, json!({"error": "no"})))
            };
            let f = Fake::new(vec![reply]);
            let (mut a, saved, _rx) = pog_app(0);
            a.hs = Some(fake_client(&f));
            let (tx, rx) = channel();
            a.hs_tx = tx;
            a.hs_notes = rx;
            enter(&mut a, "PogChamp PogChamp", 1);
            // handed to the server, not yet counted: the answer decides
            assert!(a.usage.is_empty());
            let t0 = Instant::now();
            // the answer comes from another thread: a loaded runner gets time, a quick one leaves at once
            while t0.elapsed() < Duration::from_secs(10) && a.usage.is_empty() == ok {
                crate::feed::drain_hs(&mut a);
                if !ok && t0.elapsed() > Duration::from_millis(300) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            crate::feed::drain_hs(&mut a);
            assert!(
                near(walk_score(&a), want),
                "ok={ok} score={}",
                walk_score(&a)
            );
            assert_eq!(saved.try_recv().is_ok(), ok);
        }
    }

    /// a kick room where this account has itself used one of kick's own emotes.
    fn kick_room(a: &mut App, id: &str) {
        let e = heatsync_core::emote::Emote {
            name: "KEKW".into(),
            url: format!("https://files.kick.com/emotes/{id}/fullsize"),
            provider: "kick".into(),
            id: id.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        };
        let k = crate::refresh::key(Platform::Kick, "ex_p5");
        a.refresh.prove(&k, &e);
    }

    #[test]
    fn a_kick_send_carries_its_own_emotes_in_kicks_token_format() {
        let (mut a, rx) = app();
        // kick goes out over the relay, which takes chat only on a socket signed in with HEATSYNC_TOKEN
        a.special.web_token = true;
        a.focus = 1; // kick
        kick_room(&mut a, "37226");
        enter(&mut a, "KEKW hi KEKW", 1);
        assert_eq!(
            chats(&rx),
            vec![(
                Platform::Kick,
                "ex_p5".to_string(),
                "[emote:37226:KEKW] hi [emote:37226:KEKW]".to_string()
            )]
        );
    }

    #[test]
    fn each_typed_line_goes_out_under_its_own_send_id_the_stand_in_wears_too() {
        let (mut a, rx) = app();
        // kick goes out over the relay, which takes chat only on a socket signed in with HEATSYNC_TOKEN
        a.special.web_token = true;
        a.focus = 1; // kick
        enter(&mut a, "one", 1);
        enter(&mut a, "two", 1);
        let ids: Vec<String> = rx
            .try_iter()
            .filter_map(|o| match o {
                net::Outbound::Chat { send_id, .. } => Some(send_id),
                _ => None,
            })
            .collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.iter().all(|i| !i.is_empty()));
        assert_ne!(ids[0], ids[1], "two lines are two sends");
        let rows: Vec<_> = a.channels[1]
            .messages
            .iter()
            .filter_map(|m| m.extra.sent.as_ref().map(|s| s.id.clone()))
            .collect();
        assert_eq!(rows, ids, "the stand-in rows carry the ids that went out");
    }

    #[test]
    fn a_kick_emote_without_a_numeric_id_goes_out_as_the_plain_word() {
        let (mut a, rx) = app();
        // kick goes out over the relay, which takes chat only on a socket signed in with HEATSYNC_TOKEN
        a.special.web_token = true;
        a.focus = 1;
        kick_room(&mut a, "");
        enter(&mut a, "KEKW", 1);
        assert_eq!(chats(&rx)[0].2, "KEKW");
    }

    #[test]
    fn only_kick_gets_tokens() {
        let (mut a, rx) = app();
        a.special.web_token = true;
        // the same set in a youtube room is sent as typed (a twitch tab with no
        // login sends nothing, so the relay is the only path to read)
        kick_room(&mut a, "37226");
        a.emotes[2] = (*a.emotes[1]).clone().into();
        a.focus = 2;
        enter(&mut a, "KEKW", 1);
        let sent = chats(&rx);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].2, "KEKW");
    }

    /// 26 tokens + their spaces are 493 units; `tail` makes the rest.
    fn kick_line(tail: &str) -> String {
        let mut words = vec!["KEKW"; 26];
        words.push(tail);
        words.join(" ")
    }

    #[test]
    fn the_kick_cap_is_500_utf16_units_exactly() {
        let token = "[emote:37226:KEKW]";
        for (tail, tokens) in [
            ("abcdef", true),                        // 493 + 1 + 6 = 500: fits
            ("abcdefg", false),                      // 501: plain words
            ("\u{1f600}\u{1f600}\u{1f600}", true),   // astral: 3 chars are 6 units = 500
            ("\u{1f600}\u{1f600}\u{1f600}a", false), // 501
        ] {
            let (mut a, rx) = app();
            a.special.web_token = true;
            a.focus = 1;
            kick_room(&mut a, "37226");
            let line = kick_line(tail);
            enter(&mut a, &line, 1);
            let want = if tokens {
                vec![token; 26].join(" ") + " " + tail
            } else {
                line
            };
            assert_eq!(chats(&rx)[0].2, want, "tail {tail:?}");
        }
    }

    #[test]
    fn a_kick_line_too_long_for_the_tokens_goes_out_as_plain_words() {
        let (mut a, rx) = app();
        // kick goes out over the relay, which takes chat only on a socket signed in with HEATSYNC_TOKEN
        a.special.web_token = true;
        a.focus = 1;
        kick_room(&mut a, "37226");
        // 60 words: 4 chars each plain (299 with the spaces) but 18 each as a token
        let line = vec!["KEKW"; 60].join(" ");
        enter(&mut a, &line, 1);
        assert_eq!(chats(&rx)[0].2, line);
    }

    #[test]
    fn a_relay_send_goes_out_once_however_many_times_enter_lands() {
        let (mut a, rx) = app();
        a.special.web_token = true;
        a.focus = 1; // kick
        enter(&mut a, "hello", 3);
        assert_eq!(
            chats(&rx),
            [(Platform::Kick, "ex_p5".to_string(), "hello".to_string())]
        );
        assert!(a.line.is_empty(), "the line went; nothing left to resend");
        a.focus = 2; // youtube
        enter(&mut a, "yo", 2);
        assert_eq!(
            chats(&rx),
            [(Platform::Youtube, "vid1".to_string(), "yo".to_string())]
        );
    }

    #[test]
    fn a_youtube_line_with_a_heatsync_login_goes_through_heatsync_not_the_relay() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"success": true, "message_id": null}),
        ))]);
        let (mut a, rx) = app();
        a.hs = Some(client(&f));
        let (tx, notes) = channel();
        a.hs_tx = tx;
        a.hs_notes = notes;
        a.focus = 2; // youtube vid1
        enter(&mut a, "yo", 1);
        assert!(chats(&rx).is_empty(), "no copy through the relay");
        assert_eq!(a.status, None, "the line in the tab is the confirmation");
        let t0 = Instant::now();
        while f.seen.lock().unwrap().is_empty() && t0.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let seen = f.seen.lock().unwrap();
        assert!(seen[0].1.ends_with("/api/cli/youtube/send"));
        assert_eq!(seen[0].3.as_ref().unwrap()["text"], "yo");
        assert_eq!(seen[0].3.as_ref().unwrap()["videoId"], "vid1");
    }

    /// the one send through a heatsync login on `focus` (0 twitch, 1 kick, 2 youtube), as its body.
    fn login_send_body(focus: usize, share: bool, text: &str) -> serde_json::Value {
        let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
        let (mut a, _rx) = app();
        a.emotes[0] = heatsync_core::emote::EmoteSet::from_list([em7("PogU")]).into();
        a.emotes[1] = heatsync_core::emote::EmoteSet::from_list([em7("PogU")]).into();
        a.share_emotes = share;
        a.hs = Some(client(&f));
        let (tx, notes) = channel();
        a.hs_tx = tx;
        a.hs_notes = notes;
        a.focus = focus;
        enter(&mut a, text, 1);
        let t0 = Instant::now();
        while f.seen.lock().unwrap().is_empty() && t0.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let seen = f.seen.lock().unwrap();
        seen[0].3.clone().unwrap()
    }

    #[test]
    fn a_twitch_or_kick_line_through_a_heatsync_login_files_its_picks_with_it() {
        for focus in [0, 1] {
            let b = login_send_body(focus, true, "PogU hello PogU");
            assert_eq!(b["text"], "PogU hello PogU", "the words go as typed");
            assert_eq!(b["emote_refs"].as_object().unwrap().len(), 1);
            assert_eq!(b["emote_refs"]["PogU"]["p"], "7tv");
            assert!(b["emote_refs"]["PogU"]["id"].is_string());
            // a line naming no emote carries none
            assert!(login_send_body(focus, true, "hello")
                .get("emote_refs")
                .is_none());
        }
    }

    #[test]
    fn with_share_emotes_off_a_login_send_carries_no_emote_refs() {
        for focus in [0, 1] {
            let b = login_send_body(focus, false, "PogU hello");
            assert_eq!(b["text"], "PogU hello");
            assert!(b.get("emote_refs").is_none());
        }
    }

    #[test]
    fn a_youtube_login_send_never_carries_emote_refs() {
        let b = login_send_body(2, true, "PogU hello");
        assert!(b.get("emote_refs").is_none());
    }

    #[test]
    fn a_twitch_and_a_direct_kick_send_go_out_once() {
        let (mut a, _rx) = app();
        let (ttx, trx) = channel();
        a.twitch_tx = Some(ttx);
        a.focus = 0;
        enter(&mut a, "hi twitch", 2);
        assert_eq!(trx.try_iter().count(), 1);
        let (ktx, krx) = channel();
        a.kick_tx = Some(ktx);
        a.focus = 1;
        enter(&mut a, "hi kick", 2);
        assert_eq!(krx.try_iter().count(), 1);
    }

    #[test]
    fn a_send_with_no_login_of_any_kind_says_which_login_to_make_and_that_no_account_is_needed() {
        let (mut a, _rx) = app();
        a.out = None;
        a.hs = None;
        a.focus = 0; // twitch
        enter(&mut a, "hi", 2);
        assert_eq!(
            a.status.as_deref(),
            Some(tr("input.status_no_login_twitch"))
        );
        assert!(tr("input.status_no_login_twitch").contains("login twitch"));
        a.focus = 1; // kick
        enter(&mut a, "hi", 2);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_no_login_kick")));
        assert!(tr("input.status_no_login_kick").contains("login kick"));
    }

    #[test]
    fn a_direct_send_carries_its_picks_for_a_ticket_and_only_the_picks() {
        let (mut a, _rx) = app();
        a.emotes[0] = heatsync_core::emote::EmoteSet::from_list([em7("PogU")]).into();
        let (ttx, trx) = channel();
        a.twitch_tx = Some(ttx);
        a.focus = 0;
        enter(&mut a, "PogU hello PogU", 2);
        let sent = trx.try_recv().unwrap();
        assert_eq!(sent.1, "PogU hello PogU", "the words go as typed");
        let tag = sent.3.expect("a direct send carries a tag");
        assert_eq!(tag.refs.len(), 1);
        assert_eq!(tag.refs["PogU"]["p"], "7tv");
        enter(&mut a, "no emotes here", 2);
        assert!(trx.try_recv().unwrap().3.unwrap().refs.is_empty());
    }

    #[test]
    fn with_share_emotes_off_a_direct_send_carries_nothing_to_file_on_twitch_or_kick() {
        let (mut a, _rx) = app();
        a.emotes[0] = heatsync_core::emote::EmoteSet::from_list([em7("PogU")]).into();
        a.emotes[1] = heatsync_core::emote::EmoteSet::from_list([em7("PogU")]).into();
        a.share_emotes = false;
        let (ttx, trx) = channel();
        a.twitch_tx = Some(ttx);
        a.focus = 0;
        enter(&mut a, "PogU hello", 2);
        let sent = trx.try_recv().unwrap();
        assert_eq!(sent.1, "PogU hello", "the words go as typed");
        assert!(sent.3.is_none(), "no picks, and no hello either");
        let (ktx, krx) = channel();
        a.kick_tx = Some(ktx);
        a.focus = 1;
        enter(&mut a, "PogU hello", 2);
        assert!(krx.try_recv().unwrap().3.is_none());
        // back on, the next line carries its picks again: no restart
        a.share_emotes = true;
        a.focus = 0;
        enter(&mut a, "PogU again", 2);
        assert_eq!(trx.try_recv().unwrap().3.unwrap().refs.len(), 1);
    }

    /// a merged twitch+kick tab (x_7), twitch via its own sender, kick via the relay.
    fn merged() -> (
        App,
        Receiver<net::Outbound>,
        Receiver<crate::twitch::Ask>,
        Sender<crate::twitch::Note>,
    ) {
        let (mut a, rx) = app();
        let (ttx, trx) = channel();
        a.twitch_tx = Some(ttx);
        let (ntx, nrx) = channel();
        a.twitch_notes = Some(nrx);
        // kick goes out over the relay: a socket that takes chat (a HEATSYNC_TOKEN run)
        a.special.web_token = true;
        a.channels[0].extra = vec![(Platform::Kick, "x_7".into())];
        // the send is to both feeds (an untouched tab sends to one: see `an_untouched_tab_sends_to_its_one_channel`)
        assert!(a.channels[0].toggle_send("kick", true, &[], &|_, _| false));
        a.focus = 0;
        a.mode = InputMode::Insert;
        (a, rx, trx, ntx)
    }

    /// where the tab's first channel's line goes now, as platforms.
    fn goes_to(a: &App) -> Vec<Platform> {
        a.channels[0]
            .send_legs(&[], &|_, _| false, None)
            .iter()
            .map(|l| l.0)
            .collect()
    }

    fn press(a: &mut App, code: KeyCode, m: KeyModifiers) {
        handle_key(a, crossterm::event::KeyEvent::new(code, m));
    }

    fn typed(a: &mut App, text: &str) {
        a.line.replace_range(0, a.line.text().chars().count(), text);
    }

    #[test]
    fn tab_opens_the_emote_list_only_with_the_setting_on() {
        let (mut a, _saved, _rx) = pog_app(0);
        // off: the classic tab completes in place and no list opens
        typed(&mut a, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert_ne!(a.line.text(), "pog", "completed in place");
        // on: the first tab opens the list and leaves the text alone
        a.tab_list = true;
        a.completion = None;
        typed(&mut a, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "pog");
        assert_eq!(a.tab_pick.as_ref().map(|p| p.height()), Some(3));
        // tab and arrows move, wrapping; shift-tab / up go back
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut a, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(a.tab_pick.as_ref().map(|p| p.sel()), Some(2));
        press(&mut a, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(a.tab_pick.as_ref().map(|p| p.sel()), Some(0));
        press(&mut a, KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(a.tab_pick.as_ref().map(|p| p.sel()), Some(2));
        // enter inserts the pick (and sends nothing)
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert!(
            ["PogU ", "PogChamp ", "MegaPog "].contains(&a.line.text().as_str()),
            "{:?}",
            a.line.text()
        );
        // esc closes and leaves the text; another key closes and types
        typed(&mut a, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut a, KeyCode::Esc, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert_eq!(a.line.text(), "pog");
        assert!(a.mode == InputMode::Insert);
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut a, KeyCode::Char('z'), KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert_eq!(a.line.text(), "pogz");
    }

    /// the person types `text` a key at a time (the real path: the list follows each one).
    fn keys(a: &mut App, text: &str) {
        for c in text.chars() {
            press(a, KeyCode::Char(c), KeyModifiers::NONE);
        }
    }

    /// what the open list shows, one string per row.
    fn rows(a: &App) -> Vec<String> {
        a.tab_pick
            .as_ref()
            .map(|p| {
                p.lines(120)
                    .iter()
                    .map(|l| l.spans[0].content.to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// the words of the local note rows in the focused tab.
    fn notes(a: &App) -> Vec<String> {
        a.channels[a.focus]
            .messages
            .iter()
            .filter_map(|m| m.note.as_ref().map(|n| n.what.clone()))
            .collect()
    }

    #[test]
    fn a_slash_opens_the_command_list_and_it_narrows_as_you_type() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/");
        assert!(a.tab_pick.is_some(), "a slash at the start opens the list");
        assert_eq!(rows(&a).len(), ROWS_MAX, "all of them, the window shows 8");
        keys(&mut a, "tim");
        let r = rows(&a);
        assert!(r[0].contains("/timeout <user> [10m|1h] [reason]"), "{r:?}");
        assert!(r[0].contains(tr("slash.d_timeout")), "{r:?}");
        assert_eq!(r.len(), 2, "narrowed to what holds `tim`: {r:?}");
        keys(&mut a, "x");
        assert!(a.tab_pick.is_none(), "nothing matches: no list");
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        // a slash that is not the first character opens nothing
        typed(&mut a, "");
        keys(&mut a, "hi /ti");
        assert!(a.tab_pick.is_none());
    }

    #[test]
    fn aliases_match_and_prefixes_come_before_contains() {
        let (mut a, _rx, _trx, _ntx) = merged();
        keys(&mut a, "/lea");
        assert!(rows(&a)[0].starts_with(" /part"), "leave is part's alias");
        typed(&mut a, "");
        keys(&mut a, "/bl");
        let r = rows(&a);
        assert!(r[0].starts_with(" /block "), "{r:?}");
        assert!(
            r[6].starts_with(" /unblock ") && r[7].starts_with(" /unblockemote"),
            "contains comes last: {r:?}"
        );
    }

    #[test]
    fn enter_on_the_list_fills_the_command_and_never_sends() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/ti");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/timeout ");
        assert!(a.tab_pick.is_none(), "the list closes on the pick");
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        assert!(notes(&a).is_empty());
        // arrows move, and enter takes the row under the pick
        typed(&mut a, "");
        keys(&mut a, "/un");
        press(&mut a, KeyCode::Down, KeyModifiers::NONE);
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/unbanrequests ");
    }

    #[test]
    fn enter_on_a_whole_command_that_needs_nothing_runs_it_in_one_press() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/mentions");
        assert!(a.tab_pick.is_some());
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty(), "it ran, not just filled");
        assert!(a.tab_pick.is_none());
        assert_eq!(a.channels[a.focus].kind, heatsync_core::TabKind::Mentions);
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        // an alias typed whole counts the same
        let (mut a, _rx, _trx, _ntx) = merged();
        keys(&mut a, "/exit");
        let k = crossterm::event::KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        assert!(handle_key(&mut a, k) == Flow::Quit);
    }

    #[test]
    fn enter_on_a_whole_command_that_needs_an_argument_fills_a_space_and_keeps_the_box() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/join");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/join ");
        assert!(a.tab_pick.is_none());
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        assert!(a.status.is_none(), "nothing ran");
    }

    #[test]
    fn the_exact_name_is_the_pick_and_me_goes_out_as_it_always_did() {
        // /op and /w pick themselves, not /open or /whispers
        for (typed_text, want) in [("/op", "/op "), ("/w", "/w "), ("/j", "/join ")] {
            let (mut a, rx, trx, _ntx) = merged();
            keys(&mut a, typed_text);
            press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
            assert_eq!(a.line.text(), want);
            assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        }
        // a bare /me is the platform's line, as with the list closed
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/me");
        assert!(rows(&a)[0].starts_with(" /me "), "{:?}", rows(&a));
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty());
        assert_eq!((trx.try_iter().count(), rx.try_iter().count()), (1, 1));
        // and /me hi goes as before
        keys(&mut a, "/me hi");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(trx.try_iter().count(), 1);
    }

    #[test]
    fn a_slash_that_is_not_followed_by_a_letter_is_text_and_opens_no_list() {
        for line in ["/3", "/:)", "/ツ", "/ hello", "/3 apples"] {
            let (mut a, _rx, trx, _ntx) = merged();
            keys(&mut a, line);
            assert!(a.tab_pick.is_none(), "{line} opened a list");
            press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
            assert!(a.line.is_empty(), "{line} was not sent");
            assert_eq!(trx.try_iter().count(), 1, "{line}");
            assert!(a
                .status
                .as_deref()
                .is_none_or(|s| !s.contains("not a command")));
        }
        // a letter word that is nothing refuses, even through /r/foo
        let (mut a, _rx, trx, _ntx) = merged();
        keys(&mut a, "/r/foo");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/r/foo");
        assert_eq!(trx.try_iter().count(), 0);
    }

    #[test]
    fn a_command_that_sends_nothing_leaves_the_reply_target_alone() {
        let (mut a, _rx, trx, _ntx) = merged();
        a.reply = Some(("m1".into(), "bob".into()));
        typed(&mut a, "/help");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty());
        assert!(a.reply.is_some(), "/help took the reply target");
        assert_eq!(trx.try_iter().count(), 0);
        // a chat line still takes it
        keys(&mut a, "hi");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.reply.is_none());
    }

    #[test]
    fn case_and_trailing_spaces_do_not_stop_a_command() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/MENTIONS  ");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty(), "ran");
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        keys(&mut a, "/MENTIONS");
        assert!(a.tab_pick.is_some());
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty(), "ran with the list open too");
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
    }

    #[test]
    fn the_list_and_the_reply_target_and_the_tab_and_backspace() {
        let (mut a, rx, trx, _ntx) = merged();
        // a reply target set while the list opens survives the pick
        a.reply = Some(("m1".into(), "bob".into()));
        keys(&mut a, "/ti");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/timeout ");
        assert!(a.reply.is_some());
        // backspace to an empty box closes it
        typed(&mut a, "");
        keys(&mut a, "/");
        assert!(a.tab_pick.is_some());
        press(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
        assert!(a.line.is_empty() && a.tab_pick.is_none());
        // a tab switched under an open list closes it; nothing is sent, the draft stays
        keys(&mut a, "/ti");
        assert!(a.tab_pick.is_some());
        a.focus = 1;
        assert!(drop_stale_list(&mut a));
        assert!(a.tab_pick.is_none());
        assert_eq!(a.line.text(), "/ti");
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
    }

    #[test]
    fn the_list_draws_in_a_narrow_and_a_short_terminal() {
        use ratatui::{backend::TestBackend, Terminal};
        for (w, h) in [(20u16, 24u16), (80, 5), (20, 5), (1, 1)] {
            let (mut a, _rx, _trx, _ntx) = merged();
            keys(&mut a, "/");
            assert!(a.tab_pick.is_some());
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| crate::draw::ui(f, &a)).unwrap();
        }
    }

    #[test]
    fn tab_picks_the_one_command_left_and_walks_when_there_are_more() {
        let (mut a, _rx, _trx, _ntx) = merged();
        keys(&mut a, "/ment");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/mentions ");
        typed(&mut a, "");
        keys(&mut a, "/un");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.tab_pick.as_ref().map(|p| p.sel()), Some(1), "tab moves");
        assert_eq!(a.line.text(), "/un");
    }

    #[test]
    fn esc_closes_the_command_list_and_keeps_the_text() {
        let (mut a, _rx, _trx, _ntx) = merged();
        keys(&mut a, "/ti");
        press(&mut a, KeyCode::Esc, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert_eq!(a.line.text(), "/ti");
        assert!(
            a.mode == InputMode::Insert,
            "esc closed the list, not the box"
        );
        // moving the cursor does not bring it back; typing does
        press(&mut a, KeyCode::Left, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        press(&mut a, KeyCode::End, KeyModifiers::NONE);
        keys(&mut a, "m");
        assert!(a.tab_pick.is_some());
    }

    #[test]
    fn a_colon_word_lists_the_rooms_emotes_and_enter_fills_the_name_over_the_colon() {
        let (mut a, _saved, _rx) = pog_app(0);
        a.colon_order = heatsync_core::complete::ColonOrder::Emotes;
        keys(&mut a, "hi :p");
        assert!(a.tab_pick.is_none(), "one letter is too few");
        keys(&mut a, "o");
        let p = a.tab_pick.as_ref().expect("two letters open the list");
        assert!(p.is_colon());
        assert!(rows(&a).len() > 3, "{:?}", rows(&a));
        assert_eq!(rows(&a)[0].trim(), "PogU", "the room's own first");
        assert_eq!(
            rows(&a)[2].trim(),
            "MegaPog",
            "then the globals, then the emoji"
        );
        press(&mut a, KeyCode::Down, KeyModifiers::NONE);
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert!(
            a.line.text().starts_with("hi Pog") && !a.line.text().contains(':'),
            "{:?}",
            a.line.text()
        );
    }

    #[test]
    fn a_colon_word_names_emoji_and_enter_puts_the_glyph_over_the_colon() {
        let (mut a, _saved, _rx) = pog_app(0);
        keys(&mut a, "gg :skull");
        let r = rows(&a);
        assert!(
            r[0].contains("\u{1F480} skull"),
            "the emoji named exactly what was typed leads: {r:?}"
        );
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "gg \u{1F480} ", "the glyph, not the name");
    }

    #[test]
    fn tab_picks_the_highlighted_row_of_the_open_colon_list_like_enter() {
        let (mut a, _saved, _rx) = pog_app(0);
        a.colon_order = heatsync_core::complete::ColonOrder::Emotes;
        keys(&mut a, "gg :skull");
        assert!(a.tab_pick.as_ref().is_some_and(|p| p.is_colon()));
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none(), "the list is spent");
        assert_eq!(a.line.text(), "gg \u{1F480} ", "the glyph, not the name");
        // the arrows still move the highlight, and tab then takes that row
        typed(&mut a, "");
        keys(&mut a, ":po");
        press(&mut a, KeyCode::Down, KeyModifiers::NONE);
        let want = rows(&a)[1].trim().to_string();
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert!(a.line.text().starts_with(&want), "{:?}", a.line.text());
    }

    #[test]
    fn the_colon_list_leads_with_the_emoji_unless_told_otherwise() {
        let (mut a, _saved, _rx) = pog_app(0);
        a.emotes[0] = heatsync_core::emote::EmoteSet::from_list([em7("nightBot")]).into();
        keys(&mut a, "gg :night");
        let r = rows(&a);
        assert!(r[0].contains("\u{1F303}"), "night with stars: {r:?}");
        assert!(r[1].contains("\u{1F309}"), "bridge at night: {r:?}");
        assert!(r[2].contains("nightBot"), "the emotes follow: {r:?}");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "gg \u{1F303} ", "tab takes the top row");
        // ":3" is a word, never a search: no list opens and tab leaves it
        typed(&mut a, "");
        keys(&mut a, ":3");
        assert!(a.tab_pick.is_none(), "no list for one character");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), ":3");
        // the list shut: tab takes the same first row, and a bare word has no emoji
        typed(&mut a, "");
        keys(&mut a, ":night");
        press(&mut a, KeyCode::Esc, KeyModifiers::NONE);
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "\u{1F303} ");
        typed(&mut a, "");
        a.mode = InputMode::Insert;
        keys(&mut a, "night");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "nightBot ");
    }

    #[test]
    fn tab_on_a_colon_word_walks_the_emotes_then_the_emoji_and_a_bare_word_gets_none() {
        let (mut a, _saved, _rx) = pog_app(0);
        // the room's emote of that name comes before the emoji: typing it sends the emote
        keys(&mut a, ":pogu");
        press(&mut a, KeyCode::Esc, KeyModifiers::NONE);
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "PogU ", "the room first, the colon gone");
        typed(&mut a, "");
        keys(&mut a, ":skul");
        press(&mut a, KeyCode::Esc, KeyModifiers::NONE);
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "\u{1F480} ");
        typed(&mut a, "");
        keys(&mut a, "skul");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "skul", "no colon, no emoji");
    }

    #[test]
    fn the_colon_list_narrows_as_it_is_typed_and_esc_closes_it_until_the_text_changes() {
        let (mut a, _saved, _rx) = pog_app(0);
        keys(&mut a, ":po");
        assert!(rows(&a).len() > 3, "the three emotes, then the emoji");
        keys(&mut a, "gc");
        assert_eq!(rows(&a).len(), 1, "{:?}", rows(&a));
        press(&mut a, KeyCode::Esc, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert_eq!(a.line.text(), ":pogc");
        assert!(
            a.mode == InputMode::Insert,
            "esc closed the list, not the box"
        );
        keys(&mut a, "h");
        assert!(a.tab_pick.is_some(), "typing again brings it back");
        keys(&mut a, "x");
        assert!(a.tab_pick.is_none(), "nothing matches: no list");
        keys(&mut a, " ");
        assert!(a.tab_pick.is_none());
    }

    #[test]
    fn a_slash_command_still_wins_over_a_colon_and_a_space_closes_the_colon_list() {
        let (mut a, _saved, _rx) = pog_app(0);
        keys(&mut a, ":pog ");
        assert!(a.tab_pick.is_none(), "a space ends the word");
        typed(&mut a, "");
        keys(&mut a, "/me");
        assert!(a
            .tab_pick
            .as_ref()
            .is_some_and(|p| p.is_cmds() && !p.is_colon()));
    }

    #[test]
    fn a_space_after_the_command_closes_the_list_and_enter_sends_as_before() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/me");
        assert!(a.tab_pick.is_some());
        keys(&mut a, " ");
        assert!(a.tab_pick.is_none(), "a space after the name closes it");
        keys(&mut a, "waves");
        assert!(a.tab_pick.is_none());
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty(), "the line went");
        assert_eq!(trx.try_iter().count(), 1, "twitch got /me waves");
        assert_eq!(rx.try_iter().count(), 1, "and so did kick");
    }

    #[test]
    fn the_hide_switches_are_slash_commands_with_no_key_of_their_own() {
        let (mut a, rx, trx, _ntx) = merged();
        typed(&mut a, "/hidebots");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.filters.bots && !a.filters.cmds);
        typed(&mut a, "/hidebots");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(!a.filters.bots, "the same word turns it back off");
        for c in ['O', 'C', 'R'] {
            press(&mut a, KeyCode::Char(c), KeyModifiers::SHIFT);
        }
        assert!(!a.filters.bots && !a.filters.cmds && !a.filters.dupes);
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
    }

    #[test]
    fn help_prints_into_the_tab_as_local_rows_and_sends_nothing() {
        let (mut a, rx, trx, _ntx) = merged();
        // the fixture's tab keeps 50 rows and /help is longer than that: a real tab keeps 200
        let ch = &a.channels[0];
        let mut roomy = heatsync_core::Channel::new(&ch.name, ch.platform, 200);
        roomy.extra.clone_from(&ch.extra);
        a.channels[0] = roomy;
        typed(&mut a, "/help");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty());
        let n = notes(&a);
        assert!(n.contains(&tr("slash.g_mod").to_string()));
        assert!(n.iter().any(|r| r.contains("/join <channel>")));
        assert_eq!(n.len(), heatsync_core::cmds::TABLE.len() + 9);
        assert!(a.channels[0].messages.iter().all(|m| m.extra.local));
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        typed(&mut a, "/help timeout");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(
            notes(&a).last().map(String::as_str),
            Some(format!("  {}", tr("slash.d_timeout")).as_str())
        );
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
    }

    #[test]
    fn a_word_that_is_no_command_is_refused_and_the_text_stays() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/unraid bob");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/unraid bob", "the draft stays in the box");
        assert_eq!(
            a.status.as_deref(),
            Some("/unraid is not a command — /help lists them, //word says /word")
        );
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        assert!(notes(&a).is_empty());
        // `//` still sends a literal slash line
        typed(&mut a, "//unraid bob");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(trx.try_iter().count(), 1);
    }

    #[test]
    fn the_table_and_the_composer_agree_on_the_mod_commands() {
        use heatsync_core::cmds::{Route, TABLE};
        for s in TABLE.iter().filter(|s| s.route == Route::Mod) {
            for n in std::iter::once(&s.name).chain(s.aliases) {
                assert!(
                    modcmd::parse(&format!("/{n} bob"), |_| None).is_some(),
                    "/{n} is a mod row the composer does not run"
                );
            }
        }
        // and the composer runs nothing the table does not list
        for s in TABLE.iter().filter(|s| s.route != Route::Mod) {
            assert!(modcmd::parse(&format!("/{} bob", s.name), |_| None).is_none());
        }
        assert!(modcmd::parse("/vip bob", |_| None).is_none());
    }

    #[test]
    fn a_list_left_open_closes_when_the_line_or_the_tab_changes_under_it() {
        let (mut a, _saved, _rx) = pog_app(0);
        a.tab_list = true;
        typed(&mut a, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert!(
            a.tab_pick.is_some() && !drop_stale_list(&mut a),
            "its own state is fresh"
        );
        // the text is replaced from outside (refused words handed back): the list goes, enter inserts nothing
        typed(&mut a, "something else");
        assert!(drop_stale_list(&mut a));
        assert!(a.tab_pick.is_none());
        // a tab switch
        typed(&mut a, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert!(a.tab_pick.is_some());
        a.focus = 1;
        assert!(drop_stale_list(&mut a));
    }

    #[test]
    fn the_list_needs_two_letters_and_a_match() {
        let (mut a, _saved, _rx) = pog_app(0);
        a.tab_list = true;
        for word in ["p", "qqxx"] {
            typed(&mut a, word);
            press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
            assert!(a.tab_pick.is_none(), "{word}");
        }
    }

    #[test]
    fn capital_l_turns_the_list_off_and_on_and_says_which() {
        let (mut a, _saved, _rx) = pog_app(0);
        a.mode = InputMode::Normal;
        assert!(!a.tab_list, "off by default");
        press(&mut a, KeyCode::Char('L'), KeyModifiers::SHIFT);
        assert!(a.tab_list);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_tablist_on")));
        press(&mut a, KeyCode::Char('L'), KeyModifiers::SHIFT);
        assert!(!a.tab_list);
    }

    #[test]
    fn a_merged_tab_sends_to_every_leg_until_you_pick() {
        let (mut a, rx, trx, _n) = merged();
        enter(&mut a, "one line", 1);
        assert_eq!(trx.try_iter().count(), 1);
        let got = chats(&rx);
        assert_eq!(got.len(), 1, "the kick leg gets its own copy");
        assert_eq!((got[0].0, got[0].2.as_str()), (Platform::Kick, "one line"));
        assert!(a.line.is_empty(), "went out: the box is clear");
    }

    #[test]
    fn alt_k_turns_the_kick_leg_off_and_the_line_goes_to_twitch_only() {
        let (mut a, rx, trx, _n) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        assert_eq!(goes_to(&a), vec![Platform::Twitch]);
        enter(&mut a, "just twitch", 1);
        assert_eq!(trx.try_iter().count(), 1);
        assert!(chats(&rx).is_empty());
        // alt-k again: kick is back
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "both", 1);
        assert_eq!(trx.try_iter().count(), 1);
        assert_eq!(chats(&rx).len(), 1);
    }

    #[test]
    fn me_is_an_action_on_twitchs_own_irc_and_bare_words_on_kick_and_a_face_is_added_after_the_words(
    ) {
        let (mut a, rx, trx, _n) = merged();
        enter(&mut a, "/me waves", 1);
        let tw: Vec<_> = trx.try_iter().collect();
        assert_eq!(tw[0].1, "\u{1}ACTION waves\u{1}");
        assert_eq!(
            chats(&rx)[0].2,
            "waves",
            "kick has no /me: the words, never `/me`"
        );
        // a `/me` with nothing after it is just what was typed
        enter(&mut a, "/me", 1);
        assert_eq!(trx.try_iter().next().unwrap().1, "/me");
        assert_eq!(chats(&rx)[0].2, "/me");
        enter(&mut a, "/shrug hi", 1);
        assert_eq!(trx.try_iter().next().unwrap().1, r"hi ¯\_(ツ)_/¯");
        assert_eq!(chats(&rx)[0].2, r"hi ¯\_(ツ)_/¯");
    }

    #[test]
    fn the_last_feed_cannot_be_turned_off() {
        let (mut a, _rx, _t, _n) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        press(&mut a, KeyCode::Char('t'), KeyModifiers::ALT);
        assert_eq!(goes_to(&a), vec![Platform::Twitch]);
        assert!(a.status.is_some(), "it says why");
    }

    /// alt+shift+`n`: a us terminal reports the shifted digit row as these symbols.
    fn chip(a: &mut App, n: usize) {
        let sym = "!@#$%^".chars().nth(n - 1).unwrap();
        press(
            a,
            KeyCode::Char(sym),
            KeyModifiers::ALT | KeyModifiers::SHIFT,
        );
    }

    #[test]
    fn alt_shift_digits_flip_that_chip_in_or_out_by_its_place_and_kitty_reports_the_digit() {
        let (mut a, rx, trx, _n) = merged();
        chip(&mut a, 2);
        assert_eq!(goes_to(&a), vec![Platform::Twitch], "chip 2 is kick");
        enter(&mut a, "just twitch", 1);
        assert_eq!((trx.try_iter().count(), chats(&rx).len()), (1, 0));
        // a terminal that speaks the kitty protocol sends the digit itself, still with shift
        press(
            &mut a,
            KeyCode::Char('2'),
            KeyModifiers::ALT | KeyModifiers::SHIFT,
        );
        assert_eq!(goes_to(&a), vec![Platform::Twitch, Platform::Kick]);
        // the first chip is twitch: it cannot be the one that leaves the send empty
        chip(&mut a, 2);
        chip(&mut a, 1);
        assert_eq!(goes_to(&a), vec![Platform::Twitch], "the last one stays");
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.status_send_last", &[("platform", "twitch")]).as_str())
        );
    }

    #[test]
    fn a_second_channel_of_a_platform_gets_its_own_chip_and_the_line_goes_to_each() {
        let (mut a, rx, trx, _n) = merged();
        a.channels[0].extra = vec![
            (Platform::Kick, "x_7".into()),
            (Platform::Twitch, "poke".into()),
        ];
        a.channels[0].send = Default::default();
        // chips in the tab's order: twitch, kick, then the extra twitch channel; only the first is on
        let chips = a.channels[0].send_chips(&[], &|_, _| false, None);
        let marks: Vec<_> = chips.iter().map(|c| (c.tag.as_str(), c.on)).collect();
        assert_eq!(marks, [("T1", true), ("K", false), ("T2", false)]);
        chip(&mut a, 3);
        enter(&mut a, "both twitches", 1);
        let to: Vec<_> = trx.try_iter().map(|t| t.0).collect();
        assert_eq!(to, ["x_7", "poke"], "each twitch channel gets its copy");
        assert!(chats(&rx).is_empty(), "kick was not asked");
    }

    #[test]
    fn a_refusal_on_a_second_channel_is_said_for_that_channel_alone() {
        let (mut a, _rx, _trx, ntx) = merged();
        a.channels[0].extra = vec![
            (Platform::Kick, "x_7".into()),
            (Platform::Twitch, "poke".into()),
        ];
        chip(&mut a, 3);
        enter(&mut a, "hello", 1);
        ntx.send(crate::twitch::Note {
            channel: Some("poke".into()),
            text: "slow mode".into(),
            held: false,
            lock: None,
        })
        .unwrap();
        crate::feed::drain_twitch(&mut a);
        let said: Vec<String> = a.channels[0]
            .messages
            .iter()
            .filter_map(|m| match &m.extra.send {
                Some(heatsync_core::SendMark::Refused(w)) => Some(w.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].contains("refused on twitch:poke: slow mode"),
            "{said:?}"
        );
        assert!(
            !said[0].contains("refused on twitch:x_7") && !said[0].contains("refused on kick"),
            "{said:?}"
        );
    }

    #[test]
    fn a_chip_past_the_tabs_last_does_nothing_and_a_reply_held_to_its_line_says_so() {
        let (mut a, _rx, _t, _n) = merged();
        let before = goes_to(&a);
        chip(&mut a, 5);
        assert_eq!(goes_to(&a), before);
        assert!(a.status.is_none());
        // a reply goes only to the leg of the line it answers: flipping a chip changes nothing
        let mut m = crate::sendmark::stand_in(Platform::Kick, "x_7", "bob", "yo", 1);
        m.extra.send = None;
        m.id = Some("k-1".into());
        m.platform = Platform::Kick;
        a.channels[0].messages.push_back(m);
        a.channels[0].extra.push((Platform::Kick, "other".into()));
        a.reply = Some(("k-1".into(), "bob".into()));
        chip(&mut a, 1);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_send_reply")));
    }

    #[test]
    fn an_untouched_tab_sends_to_its_one_channel() {
        let (mut a, rx, trx, _n) = merged();
        a.channels[0].send = Default::default();
        assert_eq!(goes_to(&a), vec![Platform::Twitch]);
        enter(&mut a, "one place", 1);
        assert_eq!(trx.try_iter().count(), 1);
        assert!(chats(&rx).is_empty(), "kick was never asked");
    }

    #[test]
    fn an_untouched_tab_whose_kick_stream_is_the_live_one_sends_to_kick() {
        let (mut a, _rx, _t, _n) = merged();
        a.channels[0].send = Default::default();
        a.streams.seed_live([(Platform::Kick, "x_7".to_string())]);
        let live = |p: Platform, n: &str| a.streams.is_live(p, n);
        let ch = &a.channels[0];
        let to: Vec<_> = ch.send_legs(&[], &live, None).iter().map(|l| l.0).collect();
        assert_eq!(to, vec![Platform::Kick]);
    }

    #[test]
    fn ctrl_n_steps_the_send_to_the_next_channel_and_wraps() {
        let (mut a, _rx, _t, _n) = merged();
        a.channels[0].send = Default::default();
        press(&mut a, KeyCode::Char('n'), KeyModifiers::CONTROL);
        assert_eq!(goes_to(&a), vec![Platform::Kick]);
        press(&mut a, KeyCode::Char('n'), KeyModifiers::CONTROL);
        assert_eq!(goes_to(&a), vec![Platform::Twitch]);
    }

    #[test]
    fn the_send_keys_do_nothing_on_a_tab_with_one_source() {
        let (mut a, _rx, _t, _n) = merged();
        a.channels[0].extra.clear();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        assert_eq!(goes_to(&a).len(), 1);
        assert!(a.status.is_none());
    }

    #[test]
    fn a_reply_goes_only_to_the_leg_of_the_line_it_answers() {
        let (mut a, rx, trx, _n) = merged();
        let mut m = a.channels[0].messages.back().cloned().unwrap_or_else(|| {
            let mut m = crate::sendmark::stand_in(Platform::Kick, "x_7", "bob", "yo", 1);
            m.extra.send = None;
            m
        });
        m.id = Some("k-1".into());
        m.platform = Platform::Kick;
        m.user = "bob".into();
        a.channels[0].messages.push_back(m);
        a.reply = Some(("k-1".into(), "bob".into()));
        enter(&mut a, "yo", 1);
        let tw: Vec<_> = trx.try_iter().collect();
        assert_eq!(tw.len(), 1);
        assert!(tw[0].2.is_none(), "twitch cannot thread a kick line");
        assert_eq!(chats(&rx).len(), 1);
    }

    // youtube has no reply threading: the answer opens with the name it answers, once, whatever way the name
    // reads (a youtube chatter's comes with its @), and the stand-in row reads the same as what went out
    #[test]
    fn a_reply_to_a_youtube_line_opens_with_its_at_name_and_the_stand_in_says_the_same() {
        let (mut a, rx) = app();
        a.special.web_token = true;
        a.focus = a.channels.len() - 1;
        a.mode = InputMode::Insert;
        let mut m = crate::sendmark::stand_in(Platform::Youtube, "vid1", "@Bob", "yo", 1);
        m.extra.send = None;
        m.id = Some("yt-1".into());
        m.user = "@Bob".into();
        a.channels[a.focus].messages.push_back(m);
        a.reply = Some(("yt-1".into(), "@Bob".into()));
        enter(&mut a, "hi", 1);
        let sent = chats(&rx);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(
            (sent[0].0, sent[0].2.as_str()),
            (Platform::Youtube, "@Bob hi")
        );
        let row = a.channels[a.focus].messages.back().unwrap();
        assert_eq!(row.text, "@Bob hi", "the row you see is the line that went");
        // a line that already opens with the name is not given it twice
        a.reply = Some(("yt-1".into(), "@Bob".into()));
        enter(&mut a, "@bob again", 1);
        assert_eq!(chats(&rx)[0].2, "@bob again");
    }

    // a youtube send with no heatsync login and no token goes nowhere: it says to log in, keeps the words in the
    // box, files no stand-in row, and puts nothing on the socket (the server would refuse it unseen)
    #[test]
    fn a_youtube_send_with_no_heatsync_login_says_so_and_sends_nothing() {
        let (mut a, rx) = app();
        a.special.web_token = false;
        a.hs = None;
        a.focus = a.channels.len() - 1;
        let before = a.channels[a.focus].messages.len();
        enter(&mut a, "hi", 1);
        assert!(chats(&rx).is_empty());
        assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
        assert_eq!(a.channels[a.focus].messages.len(), before);
    }

    // the youtube leg of the tab cannot send (no account), twitch can: the answer goes to twitch with the
    // name it answers, one @, never "@@Bob"
    #[test]
    fn an_answer_to_a_youtube_line_that_twitch_carries_names_whom_it_answers_with_one_at() {
        let (mut a, _rx, trx, _n) = merged();
        a.special.web_token = false;
        a.channels[0].extra = vec![(Platform::Youtube, "@lofi".into())];
        let mut m = crate::sendmark::stand_in(Platform::Youtube, "@lofi", "@Bob", "yo", 1);
        m.extra.send = None;
        m.id = Some("yt-1".into());
        m.user = "@Bob".into();
        a.channels[0].messages.push_back(m);
        a.reply = Some(("yt-1".into(), "@Bob".into()));
        enter(&mut a, "hi", 1);
        let tw: Vec<_> = trx.try_iter().collect();
        assert_eq!(tw.len(), 1);
        assert_eq!(tw[0].1, "@Bob hi");
    }

    fn refuse_twitch(a: &mut App, ntx: &Sender<crate::twitch::Note>, why: &str) {
        ntx.send(crate::twitch::Note {
            channel: Some("x_7".into()),
            text: why.into(),
            held: false,
            lock: None,
        })
        .unwrap();
        crate::feed::drain_twitch(a);
    }

    #[test]
    fn alt_enter_sends_only_the_refused_leg_again_and_a_leg_with_no_link_is_not_tried() {
        let (mut a, rx, trx, ntx) = merged();
        enter(&mut a, "to both", 1);
        assert_eq!((trx.try_iter().count(), chats(&rx).len()), (1, 1));
        refuse_twitch(&mut a, &ntx, "slow mode: wait 30s");
        assert_eq!(refused_rows(&a), 1);
        // alt-enter: twitch only, its ✗ row is replaced by a fresh stand-in, kick is not posted twice
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        let again: Vec<_> = trx.try_iter().collect();
        assert_eq!(
            (again.len(), again[0].0.as_str(), again[0].1.as_str()),
            (1, "x_7", "to both")
        );
        assert!(
            chats(&rx).is_empty(),
            "the leg that posted is never sent twice"
        );
        assert_eq!(refused_rows(&a), 0);
        // nothing refused left: it says so and sends nothing
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_resend_none")));
        assert_eq!(trx.try_iter().count(), 0);
        // a refused leg whose account is not linked is left alone
        refuse_twitch(&mut a, &ntx, "again");
        a.unlinked.insert(Platform::Twitch);
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!((trx.try_iter().count(), refused_rows(&a)), (0, 1));
    }

    #[test]
    fn a_leg_that_cannot_be_handed_over_keeps_its_refused_row() {
        let (mut a, _rx, trx, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "hi", 1);
        refuse_twitch(&mut a, &ntx, "slow mode");
        assert_eq!(refused_rows(&a), 1);
        drop(trx); // the twitch sender is gone: the send cannot leave
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!(refused_rows(&a), 1, "the line is not silently lost");
    }

    #[test]
    fn alt_enter_empties_a_box_that_holds_the_very_words_it_sends_again() {
        let (mut a, _rx, trx, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "first", 1);
        refuse_twitch(&mut a, &ntx, "slow mode");
        assert_eq!(a.line.text(), "first", "handed back to the box");
        let _ = trx.try_iter().count();
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!(trx.try_iter().count(), 1);
        assert!(a.line.is_empty(), "enter now cannot post it a second time");
        // other words in the box are left alone
        refuse_twitch(&mut a, &ntx, "again");
        a.line.replace_range(0, 0, "something new");
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!(a.line.text(), "something new");
    }

    #[test]
    fn a_refused_solo_send_hands_its_words_back_to_an_empty_box() {
        let (mut a, _rx, _t, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "slow down text", 1);
        assert!(a.line.is_empty());
        refuse_twitch(&mut a, &ntx, "slow mode: wait 30s");
        assert_eq!(a.line.text(), "slow down text");
        // the refusal is the row where the line was, not a line by the box
        assert_eq!(a.status, None);
        assert!(a
            .channels
            .iter()
            .flat_map(|c| &c.messages)
            .any(|m| matches!(
                &m.extra.send,
                Some(heatsync_core::SendMark::Refused(w)) if w.contains("slow mode")
            )));
    }

    #[test]
    fn a_refusal_never_clobbers_what_you_typed_since() {
        let (mut a, _rx, _t, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "first", 1);
        a.line.replace_range(0, 0, "typing the next one");
        refuse_twitch(&mut a, &ntx, "slow mode: wait 30s");
        assert_eq!(a.line.text(), "typing the next one");
    }

    #[test]
    fn a_refusal_on_another_tab_hands_nothing_back() {
        let (mut a, _rx, _t, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "first", 1);
        a.focus = 1;
        refuse_twitch(&mut a, &ntx, "slow mode: wait 30s");
        assert!(a.line.is_empty());
    }

    #[test]
    fn a_line_that_went_to_two_feeds_is_not_handed_back_when_one_refuses() {
        let (mut a, _rx, _t, ntx) = merged();
        enter(&mut a, "to both", 1);
        refuse_twitch(&mut a, &ntx, "slow mode: wait 30s");
        assert!(a.line.is_empty(), "the kick leg went out: no second copy");
    }

    #[test]
    fn a_refusal_that_matches_no_stand_in_hands_nothing_back() {
        let (mut a, _rx, _t, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "mine", 1);
        refuse_twitch(&mut a, &ntx, "a");
        a.line.accept();
        refuse_twitch(&mut a, &ntx, "b");
        assert!(
            a.line.is_empty(),
            "already handed back once; nothing pending"
        );
    }

    #[test]
    fn a_heatsync_send_is_one_request_and_a_pending_stand_in_waits_for_the_platforms_echo() {
        let (mut a, _rx) = app();
        let f = Fake::new(vec![Ok((200, json!({}))), Ok((200, json!({})))]);
        a.hs = Some(client(&f));
        a.focus = 1;
        let rows = a.channels[1].messages.len();
        enter(&mut a, "via heatsync", 2);
        let note = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(note.sent);
        assert_eq!(f.seen.lock().unwrap().len(), 1);
        // the line itself is the platform's echo; until it lands only a pending stand-in stands
        assert_eq!(a.channels[1].messages.len(), rows + 1);
        let row = a.channels[1].messages.back().unwrap();
        assert_eq!(row.text, "via heatsync");
        assert_eq!(row.extra.send, Some(heatsync_core::SendMark::Pending));
    }

    /// a twitch emote of yours that the room's public list does not hold (your sub emote: it is in
    /// twitch's own list for you), as the word `dellorChat` on the first tab's newest row.
    fn draws_sub_emote(a: &App) -> bool {
        let m = a.channels[0].messages.back().unwrap();
        heatsync_core::emote::segments_with(&m.text, a.emotes[0].for_row(m), m.refs())
            .iter()
            .any(|s| matches!(s, heatsync_core::emote::Segment::Stack(_)))
    }

    // a sub emote is sent as typed (twitch draws it), so it is no pick and the room's public list does not
    // hold it: the line shown before its echo came was plain words, and an echo with no positions on it
    // would leave it so
    #[test]
    fn a_sub_emote_you_own_draws_on_the_line_you_just_sent_and_stays_when_the_echo_has_no_positions(
    ) {
        let (mut a, _rx) = app();
        let (ttx, _trx) = channel();
        a.twitch_tx = Some(ttx);
        a.me = vec!["me".into()];
        a.focus = 0;
        let sub = heatsync_core::subemotes::from_helix(
            &json!({"data": [{"id": "emotesv2_abc123", "name": "dellorChat"}]}),
        )
        .0;
        a.emotes[0].set_native(std::sync::Arc::from(sub), |_, _| None);
        enter(&mut a, "dellorChat hi", 1);
        let row = a.channels[0].messages.back().unwrap();
        assert_eq!(row.extra.send, Some(heatsync_core::SendMark::Pending));
        assert!(draws_sub_emote(&a), "the stand-in");
        // a word that is not yours is plain
        enter(&mut a, "otherChat hi", 1);
        assert!(!draws_sub_emote(&a), "not in your list");
        // the echo, with no positions: what the stand-in drew stays
        let (tx, rx) = channel();
        a.feed = Feed::Live {
            rx,
            start: Instant::now(),
            connected: true,
        };
        let echo = r#"{"type":"irc:message","channel":"x_7","message":{"type":"privmsg","id":"e1","username":"me","content":"dellorChat hi"}}"#;
        assert!(net::forward(heatsync_core::proto::parse(echo), &tx));
        crate::feed::drain_feed(&mut a);
        let row = a.channels[0]
            .messages
            .iter()
            .find(|m| m.id.as_deref() == Some("e1"))
            .unwrap();
        assert_eq!(row.extra.send, None, "settled");
        assert!(heatsync_core::emote::segments_with(
            &row.text,
            a.emotes[0].for_row(row),
            row.refs()
        )
        .iter()
        .any(|s| matches!(s, heatsync_core::emote::Segment::Stack(_))));
    }

    /// the heatsync answer for the kick leg of a send: the account is not linked there
    fn kick_unlinked(a: &mut App) {
        a.hs_tx
            .send(crate::hsauth::Note {
                platform: Platform::Kick,
                channel: "x_7".into(),
                text: "link your account on kick first".into(),
                sent: false,
                is_send: true,
                used: Vec::new(),
                logged_out: false,
                undo: None,
                link: true,
                words: String::new(),
            })
            .unwrap();
        crate::feed::drain_hs(a);
    }

    fn refused_rows(a: &App) -> usize {
        a.channels[0]
            .messages
            .iter()
            .filter(|m| matches!(m.extra.send, Some(heatsync_core::SendMark::Refused(_))))
            .count()
    }

    #[test]
    fn a_leg_with_no_link_is_said_once_then_skipped_and_the_account_answering_brings_it_back() {
        let (mut a, rx, trx, _n) = merged();
        enter(&mut a, "one", 1);
        assert_eq!(chats(&rx).len(), 1, "kick is asked the first time");
        kick_unlinked(&mut a);
        assert_eq!(refused_rows(&a), 1, "the one line, with the link");
        for w in ["two", "three"] {
            enter(&mut a, w, 1);
            kick_unlinked(&mut a);
        }
        assert!(chats(&rx).is_empty(), "kick sits the next sends out");
        assert_eq!(trx.try_iter().count(), 3, "twitch posts every line");
        assert_eq!(refused_rows(&a), 1, "still the one line, no row per send");
        let tags: Vec<_> = legs_here(&a, &a.channels[0], None)
            .iter()
            .map(|l| l.0)
            .collect();
        assert_eq!(tags, vec![Platform::Twitch], "the tag stops naming kick");
        // the account answers: a login or a relink brings the leg back, no restart
        let (ntx, nrx) = channel();
        a.names_rx = nrx;
        ntx.send(vec![(Platform::Kick, "me_own".into())]).unwrap();
        crate::feed::drain_hs(&mut a);
        enter(&mut a, "back", 1);
        assert_eq!(chats(&rx).len(), 1, "kick is sent again");
    }

    #[test]
    fn a_real_refusal_keeps_its_row_every_time_and_no_link_means_no_skip() {
        let (mut a, _rx, _t, _n) = merged();
        for w in ["one", "two"] {
            enter(&mut a, w, 1);
            a.hs_tx
                .send(crate::hsauth::Note {
                    platform: Platform::Kick,
                    channel: "x_7".into(),
                    text: "slow mode: wait 30s".into(),
                    sent: false,
                    is_send: true,
                    used: Vec::new(),
                    logged_out: false,
                    undo: None,
                    link: false,
                    words: String::new(),
                })
                .unwrap();
            crate::feed::drain_hs(&mut a);
        }
        assert_eq!(refused_rows(&a), 2);
        assert!(a.unlinked.is_empty());
    }

    #[test]
    fn a_tab_with_no_other_feed_still_says_why_every_time() {
        let (mut a, _rx, _t, _n) = merged();
        press(&mut a, KeyCode::Char('t'), KeyModifiers::ALT); // kick alone
        for w in ["one", "two"] {
            enter(&mut a, w, 1);
            kick_unlinked(&mut a);
        }
        assert_eq!(
            refused_rows(&a),
            2,
            "nothing else carries the line: it is blocked, loudly"
        );
    }
}

#[path = "../boxvec_tests.rs"]
mod boxvec_tests;
#[path = "../cheers_tests.rs"]
mod cheers_tests;
#[path = "../defaultleg_tests.rs"]
mod defaultleg_tests;
#[path = "../emotemenu_tests.rs"]
mod emotemenu_tests;
#[path = "../found_tests.rs"]
mod found_tests;
#[path = "../heldtests.rs"]
mod heldtests;
#[path = "../meline_tests.rs"]
mod meline_tests;
#[path = "../mockofflinetests.rs"]
mod mockofflinetests;
#[path = "../modcmdtests.rs"]
mod modcmdtests;
#[path = "../resilience_tests.rs"]
mod resilience_tests;
#[path = "../seasonask_tests.rs"]
mod seasonask_tests;
#[path = "../sendfan_tests.rs"]
mod sendfan_tests;
#[path = "../shelf_tests.rs"]
mod shelf_tests;

#[test]
fn f1_and_ctrl_slash_open_the_key_list_from_the_box_and_close_it() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Insert;
    handle_key(&mut a, KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE));
    assert_eq!(a.mode, InputMode::Keys(0));
    handle_key(&mut a, KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE));
    assert_eq!(a.mode, InputMode::Normal);
    for c in ['/', '7'] {
        a.mode = InputMode::Normal;
        handle_key(
            &mut a,
            KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL),
        );
        assert_eq!(a.mode, InputMode::Keys(0), "ctrl+{c}");
    }
    a.mode = InputMode::Settings;
    handle_key(&mut a, KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE));
    assert_eq!(
        a.mode,
        InputMode::Settings,
        "a screen of its own keeps its keys"
    );
}
