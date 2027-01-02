//! the footer at 80 columns: whole hints or none, and the composer cursor never leaves the row.

use super::*;
use crate::special::tests::app;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn row(a: &App, w: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, 1)).unwrap();
    t.draw(|f| draw_footer(f, f.area(), a, 6, &[])).unwrap();
    let b = t.backend().buffer();
    (0..w).map(|x| b[(x, 0)].symbol()).collect()
}

#[test]
fn a_hint_that_does_not_fit_is_dropped_whole() {
    let mut a = app();
    a.mode = InputMode::Cursor;
    let r = row(&a, 80);
    let r = r.trim_end();
    let labels = [
        "draw.h_move",
        "draw.h_reply",
        "draw.h_thread",
        "draw.h_card",
        "draw.h_yank",
        "draw.h_delete",
        "draw.h_block_emote",
        "draw.h_live",
    ];
    assert!(
        labels.iter().any(|l| r.ends_with(&tr(l))),
        "ends on a whole hint: {r:?}"
    );
}

#[test]
fn trim_hints_keeps_what_fits_and_nothing_cut() {
    let sp = |t: &'static str, s| Span::styled(t, s);
    let line = vec![
        sp(" tag ", palette::TAG),
        sp("a", palette::HEAD),
        sp(" one  ", palette::DIM),
        sp("b", palette::HEAD),
        sp(" two  ", palette::DIM),
    ];
    let text = |v: Vec<Span>| v.iter().map(|s| s.content.to_string()).collect::<String>();
    assert_eq!(text(trim_hints(line.clone(), 40)), " tag a one  b two  ");
    assert_eq!(text(trim_hints(line.clone(), 14)), " tag a one  ");
    // not even one hint fits: every hint goes, what is not a hint stays
    assert_eq!(text(trim_hints(line, 7)), " tag ");
}

#[test]
fn the_keys_hint_is_the_last_to_go_and_a_status_line_is_never_dropped() {
    let sp = |t: &'static str, s| Span::styled(t, s);
    let line = vec![
        sp("a", palette::HEAD),
        sp(" one  ", palette::DIM),
        sp("?", palette::HEAD),
        sp(" keys  ", palette::DIM),
        sp("q", palette::HEAD),
        sp(" quit  ", palette::DIM),
        sp("  not a channel", palette::WARN),
    ];
    let text = |v: Vec<Span>| v.iter().map(|s| s.content.to_string()).collect::<String>();
    // q goes first, then the other keys; ? and the status stay
    assert_eq!(
        text(trim_hints(line.clone(), 37)),
        "a one  ? keys    not a channel"
    );
    assert_eq!(
        text(trim_hints(line.clone(), 26)),
        "? keys    not a channel"
    );
    // only the status fits
    assert_eq!(text(trim_hints(line, 16)), "  not a channel");
}

#[test]
fn a_narrow_footer_still_names_the_keys_screen() {
    let a = app();
    let keys = tr("draw.h_keys");
    assert!(row(&a, 400).contains(keys));
    for w in 50..=80 {
        let r = row(&a, w);
        assert!(r.contains(&format!("? {keys}")), "{w}: {r:?}");
    }
}

#[test]
fn a_draft_longer_than_the_row_scrolls_so_the_end_and_the_cursor_show() {
    let mut a = app();
    a.mode = InputMode::Insert;
    let draft = format!("{} THE-END", "word ".repeat(30));
    a.line.replace_range(0, 0, &draft);
    let r = row(&a, 40);
    assert!(
        r.contains("THE-END"),
        "the end of the draft is on screen: {r:?}"
    );
    assert!(r.trim_end().chars().count() <= 40);
}

#[test]
fn a_reply_after_the_draft_never_moves_the_draft() {
    // `not logged in` after a send: it takes the room the draft leaves, the draft stays where it was
    let mut a = app();
    a.mode = InputMode::Insert;
    let draft = "abcdefghij".repeat(5);
    a.line.replace_range(0, 0, &draft);
    let bare = row(&a, 110);
    a.status = Some(tr("input.status_no_login_twitch").to_string());
    let with = row(&a, 110);
    let col = |r: &str| r.chars().position(|c| c == 'a').unwrap();
    assert_eq!(col(&bare), col(&with), "{bare:?} / {with:?}");
    assert!(with.contains(&draft), "{with:?}");
    assert!(with.contains("not logged in"), "{with:?}");
    assert!(with.trim_end().chars().count() <= 110);
    // a draft that fills the row still leaves the reply its first words
    let long = "abcdefghij".repeat(9);
    a.line.replace_range(0, draft.len(), &long);
    let r = row(&a, 100);
    assert!(r.contains("not logged in"), "{r:?}");
    assert!(r.trim_end().chars().count() <= 100);
}

#[test]
fn the_cursor_moved_back_into_a_long_draft_keeps_the_end_in_view() {
    use heatsync_core::key::{KeyCode, KeyEvent};
    let mut a = app();
    a.mode = InputMode::Insert;
    let draft = format!("{} THE-END", "word ".repeat(30));
    a.line.replace_range(0, 0, &draft);
    for _ in 0..10 {
        a.line.key(KeyEvent::bare(KeyCode::Left));
    }
    // the cursor is still inside what the row showed: nothing scrolls, the text after it stays
    let r = row(&a, 40);
    assert!(r.trim_end().ends_with("THE-END"), "{r:?}");
    // far back: the row follows the cursor and keeps a little of what comes before it
    for _ in 0..120 {
        a.line.key(KeyEvent::bare(KeyCode::Left));
    }
    let r = row(&a, 40);
    assert!(!r.contains("THE-END"), "{r:?}");
    assert!(r.contains("word word"), "{r:?}");
}

#[test]
fn the_manage_list_lines_its_columns_up() {
    let mut a = app();
    a.mode = InputMode::Manage;
    let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
    t.draw(|f| draw_manage(f, f.area(), &a)).unwrap();
    let b = t.backend().buffer();
    let rows: Vec<String> = (0..24)
        .map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect();
    // every channel row's `msg` count starts in the same column
    let cols: Vec<usize> = rows
        .iter()
        .filter(|r| r.contains(" msg"))
        .map(|r| r[..r.find(" msg").unwrap()].chars().count())
        .collect();
    assert!(cols.len() >= 2, "{rows:?}");
    assert!(cols.windows(2).all(|w| w[0] == w[1]), "{cols:?} {rows:?}");
}

#[test]
fn a_tab_with_no_source_is_just_its_name_in_manage() {
    let special = heatsync_core::Channel::special(heatsync_core::TabKind::Whispers, 8);
    assert_eq!(special.label(), special.name);
    let a = app();
    // no platform letter, as the tab bar and the desktop app write a tab: its name alone
    assert_eq!(a.channels[0].label(), "x_7");
}

/// a tab of several chats is its first chat's name alone, on the bar and in the manage list (12-28: `name+2` was
/// bloat). the same cases as the extension's tab-legs test and the desktop app's tab test.
#[test]
fn a_tab_of_several_chats_is_its_name_alone() {
    let names = |subs: &[(Platform, &str)]| {
        let mut a = app();
        a.channels.clear();
        a.emotes.clear();
        let mut ch = heatsync_core::Channel::new(subs[0].1, subs[0].0, 5);
        ch.extra = subs[1..].iter().map(|(p, n)| (*p, n.to_string())).collect();
        a.channels.push(ch);
        a.emotes.push(EmoteSet::new().into());
        (a.channels[0].label().to_string(), bar(&a, 200))
    };
    for subs in [
        vec![(Platform::Twitch, "nl_kripp")],
        vec![
            (Platform::Twitch, "nl_kripp"),
            (Platform::Youtube, "@kripp"),
        ],
        vec![
            (Platform::Twitch, "nl_kripp"),
            (Platform::Kick, "kripp"),
            (Platform::Youtube, "@kripp"),
        ],
        vec![
            (Platform::Twitch, "nl_kripp"),
            (Platform::Twitch, "other"),
            (Platform::Youtube, "@kripp"),
        ],
    ] {
        let (label, bar) = names(&subs);
        assert_eq!(label, "nl_kripp");
        assert!(
            bar.contains(" nl_kripp ") && !bar.contains('+'),
            "{subs:?}: {bar:?}"
        );
    }
}

fn parked(cursor: u64) -> String {
    let mut a = app();
    for i in 0..3 {
        let m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "bob", &format!("line {i}"), i);
        a.channels[0].deliver(m);
    }
    a.mode = InputMode::Cursor;
    a.cursor = heatsync_core::scroll::ORIGIN + cursor;
    row(&a, 120)
}

#[test]
fn the_cursor_footer_counts_what_is_below_and_says_nothing_at_zero() {
    assert!(
        parked(0).contains(&trf("draw.n_new", &[("n", "2")])),
        "{}",
        parked(0)
    );
    let at_newest = parked(2);
    assert!(
        !at_newest.contains(" new "),
        "no count at zero: {at_newest:?}"
    );
}

fn bar(a: &App, w: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, 1)).unwrap();
    t.draw(|f| draw_tabs(f, f.area(), a)).unwrap();
    let b = t.backend().buffer();
    (0..w).map(|x| b[(x, 0)].symbol()).collect()
}

#[test]
fn the_mentions_tab_sits_in_the_bar_left_of_the_rooms_and_lights_on_a_ping() {
    let mut a = app();
    crate::special::restore(&mut a, &[heatsync_core::TabKind::Mentions]);
    a.focus = a.channels.len() - 1;
    let r = bar(&a, 80);
    let (m, x) = (r.find("mentions"), r.find("x_7"));
    assert!(m.is_some() && m < x, "{r:?}");
    let mut t = Terminal::new(TestBackend::new(80, 1)).unwrap();
    let red = |a: &App, t: &mut Terminal<TestBackend>| {
        t.draw(|f| draw_tabs(f, f.area(), a)).unwrap();
        let b = t.backend().buffer();
        let at = bar(a, 80).find("mentions").unwrap() as u16;
        b[(at, 0)].fg
    };
    let calm = red(&a, &mut t);
    let me = heatsync_core::Platform::Twitch;
    crate::special::mention(
        &mut a,
        crate::mentions::Mention {
            platform: me,
            channel: "x_7".into(),
            user: "bob".into(),
            color: None,
            text: "hey me".into(),
            id: None,
            at: 0,
            emotes: Vec::new(),
        },
        false,
    );
    assert_ne!(
        red(&a, &mut t),
        calm,
        "an unread ping changes the tab's colour"
    );
}

#[test]
fn a_tab_bar_longer_than_the_row_ends_in_a_mark_and_cuts_no_name() {
    let mut a = app();
    for n in ["alpha", "bravo", "charlie", "delta", "echo"] {
        a.channels.push(Channel::new(n, Platform::Twitch, 5));
        a.emotes.push(EmoteSet::new().into());
    }
    let r = bar(&a, 30);
    assert!(r.trim_end().ends_with('\u{203a}'), "{r:?}");
    assert!(!r.contains('\u{2039}'), "{r:?}");
    // focus on the last tab: it is shown whole, with the left mark
    a.focus = a.channels.len() - 1;
    let r = bar(&a, 30);
    assert!(r.starts_with('\u{2039}') && r.contains("echo"), "{r:?}");
    // everything fits: no marks
    let r = bar(&a, 200);
    assert!(!r.contains('\u{2039}') && !r.contains('\u{203a}'), "{r:?}");
}

#[test]
fn fifty_tabs_draw_at_eighty_columns_scrolling_to_the_focus_with_no_name_cut() {
    let mut a = app();
    a.channels.clear();
    a.emotes.clear();
    for i in 0..50 {
        a.channels
            .push(Channel::new(&format!("room{i:02}"), Platform::Twitch, 5));
        a.emotes.push(EmoteSet::new().into());
    }
    for focus in [0, 1, 9, 10, 25, 48, 49] {
        a.focus = focus;
        let r = bar(&a, 80);
        assert_eq!(r.chars().count(), 80, "{r:?}");
        assert!(
            r.contains(&format!(" room{focus:02} ")),
            "focus {focus}: {r:?}"
        );
        // a cut end is a mark, and every tab shown is whole
        assert_eq!(
            r.starts_with('\u{2039}'),
            focus > 0 && !r.contains("room00"),
            "{r:?}"
        );
        for part in r
            .trim_matches(|c| c == '\u{2039}' || c == '\u{203a}' || c == ' ')
            .split('\u{2502}')
        {
            let part = part.trim();
            assert!(
                part.is_empty() || part.len() == 6,
                "a cut name {part:?} in {r:?}"
            );
        }
    }
    a.focus = 49;
    let r = bar(&a, 80);
    assert!(!r.contains('\u{203a}'), "the last tab is in view: {r:?}");
    // the narrowest bars still show the focused tab
    for w in [20, 12] {
        a.focus = 30;
        assert!(bar(&a, w).contains("room30") || w < 12, "{w}");
    }
}

#[test]
fn a_tab_reads_as_its_bare_name_never_a_prefix_an_at_or_a_platform_letter() {
    const UC: &str = "UCexample-00000000000002";
    let mut a = app();
    a.channels.clear();
    a.emotes.clear();
    let mut merged = Channel::new("mix", Platform::Twitch, 5);
    merged.extra = vec![
        (Platform::Kick, "other".into()),
        (Platform::Youtube, "@mixyt".into()),
    ];
    for ch in [
        Channel::new("f_one1", Platform::Twitch, 5),
        Channel::new("slug", Platform::Kick, 5),
        Channel::new("@d_streamer_1", Platform::Youtube, 5),
        Channel::new(UC, Platform::Youtube, 5),
        merged,
    ] {
        a.channels.push(ch);
        a.emotes.push(EmoteSet::new().into());
    }
    let r = bar(&a, 200);
    for want in [
        " f_one1 ",
        " slug ",
        " d_streamer_1 ",
        // a channel id keeps its case in the key (case-sensitive), the tab draws it lowercase
        &format!(" {} ", UC.to_lowercase()),
        " mix ",
    ] {
        assert!(r.contains(want), "{want:?} in {r:?}");
    }
    assert!(
        !r.contains('@') && !r.contains("kick:") && !r.contains("yt:"),
        "{r:?}"
    );
    // the feed's own key keeps its `@`: it is what subscribes and what is saved
    assert_eq!(a.channels[2].name, "@d_streamer_1");
    assert_eq!(a.channels[3].name, UC);
}

/// the lit state of each `[x]` chip in the box's row, by its words: true = reverse video.
fn chips_lit(a: &App, w: u16) -> Vec<(String, bool)> {
    use ratatui::style::Modifier;
    let mut t = Terminal::new(TestBackend::new(w, 1)).unwrap();
    t.draw(|f| draw_footer(f, f.area(), a, 6, &[])).unwrap();
    let b = t.backend().buffer();
    let line: Vec<&str> = (0..w).map(|x| b[(x, 0)].symbol()).collect();
    let mut out = Vec::new();
    let mut x = 0;
    while x < line.len() {
        if line[x] == "[" {
            let end = (x..line.len()).find(|i| line[*i] == "]").unwrap();
            let word: String = line[x + 1..end].concat();
            let lit = b[(x as u16 + 1, 0)].modifier.contains(Modifier::REVERSED);
            out.push((word, lit));
            x = end;
        }
        x += 1;
    }
    out
}

#[test]
fn a_merged_tabs_box_draws_a_chip_per_source_lit_where_the_line_goes() {
    let mut a = app();
    a.channels[0].extra = vec![
        (Platform::Twitch, "poke".into()),
        (Platform::Kick, "x_7".into()),
    ];
    a.mode = InputMode::Insert;
    // an untouched tab sends to its one channel; the others are there, dim, so you can see what you could add
    assert_eq!(
        chips_lit(&a, 80),
        [
            ("T1".into(), true),
            ("K".into(), false),
            ("T2".into(), false)
        ]
    );
    assert!(a.channels[0].toggle_send("twitch:poke", true, &[], &|_, _| false));
    assert_eq!(
        chips_lit(&a, 80),
        [
            ("T1".into(), true),
            ("K".into(), false),
            ("T2".into(), true)
        ]
    );
    // a platform this account cannot send on is struck through
    a.unlinked.insert(Platform::Kick);
    let mut t = Terminal::new(TestBackend::new(80, 1)).unwrap();
    t.draw(|f| draw_footer(f, f.area(), &a, 6, &[])).unwrap();
    let b = t.backend().buffer();
    let k = (0..80u16).find(|x| b[(*x, 0)].symbol() == "K").unwrap();
    assert!(b[(k, 0)]
        .modifier
        .contains(ratatui::style::Modifier::CROSSED_OUT));
    // a tab with one source has no chips, and no tag: the desktop app's box says nothing of where it goes
    let mut b = app();
    b.mode = InputMode::Insert;
    assert!(chips_lit(&b, 80).is_empty());
    assert!(!row(&b, 80).contains("x_7"), "{}", row(&b, 80));
}

/// (struck, width in cells) of the `[x]` chip named `word` in the box's row.
fn chip_look(a: &App, word: &str) -> (bool, usize) {
    use ratatui::style::Modifier;
    let mut t = Terminal::new(TestBackend::new(80, 1)).unwrap();
    t.draw(|f| draw_footer(f, f.area(), a, 6, &[])).unwrap();
    let b = t.backend().buffer();
    let line: Vec<&str> = (0..80u16).map(|x| b[(x, 0)].symbol()).collect();
    let x = (0..80usize)
        .find(|&x| line[x] == "[" && line[x + 1..].concat().starts_with(&format!("{word}]")))
        .unwrap_or_else(|| panic!("no [{word}]"));
    let end = (x..80).find(|&i| line[i] == "]").unwrap();
    (
        b[(x as u16 + 1, 0)]
            .modifier
            .contains(Modifier::CROSSED_OUT),
        end - x + 1,
    )
}

/// the site's rule (utils/youtube-leg.js ytLegOff): a chip is struck when this account cannot send on its platform
/// and a youtube chip also while its channel is not on air; linked and live it is plain; the width never moves.
#[test]
fn a_youtube_chip_is_struck_when_unlinked_or_not_live_and_plain_when_both_are_fine() {
    let mut a = app();
    a.channels[0].extra = vec![(Platform::Youtube, "@lofi".into())];
    a.mode = InputMode::Insert;
    // nothing said by youtube yet: plain (an unknown is not a verdict)
    assert!(!chip_look(&a, "Y").0, "no answer yet: plain");
    // the feed said not live: struck. twitch is never struck for being offline
    a.live_tabs.mark_off_air("@lofi", true);
    let off = chip_look(&a, "Y");
    assert!(off.0, "not live: struck");
    assert!(!chip_look(&a, "T").0);
    // connected: plain
    a.live_tabs.mark_off_air("@lofi", false);
    a.live_tabs.mark(Platform::Youtube, "@lofi", true);
    let on = chip_look(&a, "Y");
    assert!(!on.0, "linked and live: plain");
    // unlinked and live: struck
    a.unlinked.insert(Platform::Youtube);
    let cut = chip_look(&a, "Y");
    assert!(cut.0, "unlinked: struck");
    assert!(
        off.1 == on.1 && on.1 == cut.1,
        "the chip is as wide in all three"
    );
}

/// connected shows no mark and no word, only the channel count: a green dot there read as "this stream is
/// live" on a tab whose streamer was offline. a feed not there yet says so in one yellow word.
#[test]
fn a_connected_footer_has_no_dot_and_only_a_feed_not_there_yet_gets_a_word() {
    let mut a = app();
    let feed = |connected| Feed::Live {
        rx: std::sync::mpsc::channel().1,
        start: std::time::Instant::now(),
        connected,
    };
    a.twitch_tx = Some(std::sync::mpsc::channel().0);
    a.feed = feed(true);
    let tail = |r: &str| {
        let t = r.trim_end();
        t[t.rfind("  ").expect("the gap before the count") + 2..].to_string()
    };
    let r = row(&a, 160);
    let count = trf("draw.footer_count", &[("n", "6")]);
    assert_eq!(tail(&r), count, "{r:?}");
    assert!(!r.contains('\u{25cf}') && !r.contains("live"), "{r:?}");
    assert!(!r.contains(tr("draw.state_connecting")), "{r:?}");
    a.feed = feed(false);
    let r = row(&a, 160);
    let state = trf(
        "draw.footer_state",
        &[("state", tr("draw.state_connecting")), ("n", "6")],
    );
    assert_eq!(tail(&r), state, "{r:?}");
    assert!(!r.contains('\u{25cf}'), "{r:?}");
    // the word wears the palette's warn colour, the count with it; connected wears the dim one
    let colour_of = |a: &App, word: &str| {
        let mut t = Terminal::new(TestBackend::new(160, 1)).unwrap();
        t.draw(|f| draw_footer(f, f.area(), a, 6, &[])).unwrap();
        let b = t.backend().buffer();
        let row: String = (0..160).map(|x| b[(x, 0)].symbol()).collect();
        let x = row[..row.find(word).expect("the word")].chars().count() as u16;
        b[(x, 0)].fg
    };
    assert_eq!(
        colour_of(&a, tr("draw.state_connecting")),
        ratatui::style::Color::Yellow
    );
}

#[test]
fn a_logged_out_footer_shortens_its_note_before_it_loses_the_keys_screen() {
    let mut a = app();
    a.feed = Feed::Live {
        rx: std::sync::mpsc::channel().1,
        start: std::time::Instant::now(),
        connected: true,
    };
    let keys = format!("? {}", tr("draw.h_keys"));
    for w in 50..=160u16 {
        let r = row(&a, w);
        let r = r.trim_end();
        assert!(r.contains(&keys), "{w}: {r:?}");
        assert!(!r.contains('●'), "{w}: no dot: {r:?}");
        assert!(r.contains("not logged in"), "{w}: {r:?}");
        assert!(!r.contains('…'), "{w}: never a cut command: {r:?}");
    }
    let parts = |a: &App, w: u16| {
        let r = row(a, w);
        (
            r.contains("login twitch|kick`"),
            r.contains("account needed"),
            r.contains(tr("draw.state_connecting")),
        )
    };
    // connected has no word to give: the aside goes, then the command
    assert_eq!(parts(&a, 160), (true, true, false), "room for all of it");
    assert_eq!(parts(&a, 100), (true, false, false), "the aside goes first");
    assert_eq!(parts(&a, 60), (false, false, false), "then the command");
    // a feed not there yet says so, and that word goes between the two
    a.feed = Feed::Live {
        rx: std::sync::mpsc::channel().1,
        start: std::time::Instant::now(),
        connected: false,
    };
    assert_eq!(parts(&a, 160), (true, true, true), "room for all of it");
    assert_eq!(parts(&a, 110), (true, false, true), "the aside goes first");
    assert_eq!(
        parts(&a, 80),
        (true, false, false),
        "then the state's word: the command stays"
    );
    assert_eq!(parts(&a, 60), (false, false, false), "then the command");
}

#[test]
fn a_newer_version_is_the_footers_note_and_a_narrow_one_keeps_the_version() {
    let mut a = app();
    a.feed = Feed::Live {
        rx: std::sync::mpsc::channel().1,
        start: std::time::Instant::now(),
        connected: true,
    };
    a.update = crate::update::Note::with("9.9.9");
    let r = row(&a, 160);
    assert!(r.contains("9.9.9 is out · heatsync-tui update"), "{r:?}");
    assert!(!r.contains("not logged in"), "one note at a time: {r:?}");
    for w in 50..=160u16 {
        let r = row(&a, w);
        assert!(r.contains("9.9.9 is out"), "{w}: {r:?}");
        assert!(!r.contains('…'), "{w}: never a cut command: {r:?}");
    }
    assert!(
        !row(&a, 55).contains("heatsync-tui update"),
        "the command goes first"
    );
    a.status = Some("couldn't send".into());
    assert!(
        !row(&a, 160).contains("is out"),
        "a message comes before it"
    );
}

fn live(connected: bool) -> App {
    let mut a = app();
    a.feed = Feed::Live {
        rx: std::sync::mpsc::channel().1,
        start: std::time::Instant::now(),
        connected,
    };
    a
}

/// the footers a person meets: a plain one, each passive note, a message, the paused word
fn scenarios() -> Vec<(&'static str, App)> {
    let mut update = live(true);
    update.update = crate::update::Note::with("9.9.9");
    let mut status = app();
    status.status = Some("couldn't send".into());
    let mut paused = app();
    paused.paused = true;
    vec![
        ("plain", app()),
        ("logged out", live(true)),
        ("connecting", live(false)),
        ("update", update),
        ("status", status),
        ("paused", paused),
    ]
}

/// the keys whose hints the row carried before the channel count gave way first: `jk i o m ? q`
const HINTS: [&str; 6] = ["jk ", "i ", "o ", "m ", "? ", "q "];

/// which of `HINTS` the english row of each footer showed at each width from 40 to 160, as runs
/// (from this width, these bits): the floor, no later change may show fewer. measured when the state's
/// dot went (2 cells shorter): every row shows a hint sooner or where it did, but for the two with a
/// note (logged out, update), where the note's next part now fits 2 cells sooner too and, as it always
/// has, takes the room before a hint does.
#[rustfmt::skip]
const BEFORE: [(&str, &[(u16, &str)]); 6] = [
    ("plain", &[(40, "110010"), (48, "111010"), (58, "111110"), (78, "111111")]),
    ("logged out", &[(40, "000010"), (44, "100010"), (51, "110010"), (59, "111010"), (69, "111110"), (77, "000011"), (86, "100011"), (93, "110011"), (101, "111011"), (110, "000011"), (115, "100011"), (122, "110011"), (130, "111011"), (140, "111111")]),
    ("connecting", &[(40, "000010"), (44, "100010"), (51, "110010"), (59, "111010"), (69, "111110"), (77, "000011"), (86, "100011"), (93, "110011"), (94, "000011"), (96, "100011"), (103, "110011"), (111, "111011"), (121, "111111"), (123, "000011"), (125, "100011"), (132, "110011"), (140, "111011"), (150, "111111")]),
    ("update", &[(40, "000010"), (43, "100010"), (50, "110010"), (58, "111010"), (60, "000010"), (65, "100010"), (72, "110010"), (80, "111010"), (90, "111110"), (110, "111111")]),
    ("status", &[(40, "000010"), (44, "100010"), (46, "000010"), (48, "100010"), (55, "110010"), (63, "111010"), (73, "111110"), (93, "111111")]),
    ("paused", &[(40, "000010"), (41, "100010"), (48, "110010"), (56, "111010"), (66, "111110"), (86, "111111")]),
];

fn shown(r: &str) -> String {
    HINTS
        .iter()
        .map(|k| {
            if r.contains(&format!(" {k}")) {
                '1'
            } else {
                '0'
            }
        })
        .collect()
}

#[test]
fn the_channel_count_gives_way_before_any_key_hint_and_no_hint_is_lost() {
    for (name, a) in scenarios() {
        let (_, runs) = BEFORE.iter().find(|(n, _)| *n == name).unwrap();
        for w in 40..=160u16 {
            let r = row(&a, w);
            let was = runs.iter().rev().find(|(from, _)| *from <= w).unwrap().1;
            for (i, (a, b)) in was.chars().zip(shown(&r).chars()).enumerate() {
                assert!(
                    a == '0' || b == '1',
                    "{name} {w}: lost {:?}: {r:?}",
                    HINTS[i]
                );
            }
            assert!(
                r.contains(&format!("? {}", tr("draw.h_keys"))),
                "{name} {w}: {r:?}"
            );
            assert!(
                !r.contains('●') && !r.contains('○'),
                "{name} {w}: a dot: {r:?}"
            );
            assert!(!r.contains('…'), "{name} {w}: {r:?}");
        }
    }
    let a = app();
    let count = trf(
        "draw.footer_state",
        &[("state", tr("draw.state_mock")), ("n", "6")],
    );
    // room for all of it: the count shows; one cell less and it goes, the hints all stay
    assert!(row(&a, 85).contains(&count), "{:?}", row(&a, 85));
    let r = row(&a, 84);
    assert!(
        !r.contains(&count) && r.contains(tr("draw.state_mock")),
        "{r:?}"
    );
    assert_eq!(shown(&r), "111111", "{r:?}");
    // when even the essentials do not fit, the old order of cuts stands: the state's words go
    let r = row(&scenarios().remove(1).1, 80);
    assert!(r.contains("login twitch|kick`"), "{r:?}");
}

#[test]
fn the_key_row_lists_s_settings_before_the_keys_screen_and_only_where_s_is_a_command() {
    let hint = format!("s {}", tr("draw.h_settings"));
    let a = app();
    assert_eq!(a.mode, InputMode::Normal);
    let r = row(&a, 160);
    assert!(
        r.contains(&format!(
            "m {}  {hint}  ? {}",
            tr("draw.h_manage"),
            tr("draw.h_keys")
        )),
        "{r:?}"
    );
    // no tab open and the composer up: `s` types a letter, so the row stays quiet about it
    let mut typing = app();
    typing.channels.clear();
    typing.mode = InputMode::Insert;
    assert!(
        !row(&typing, 160).contains(&hint),
        "{:?}",
        row(&typing, 160)
    );
    // a mode that has its own keys shows those instead
    for mode in [InputMode::Cursor, InputMode::Manage, InputMode::Settings] {
        let mut m = app();
        m.mode = mode;
        assert!(!row(&m, 160).contains(&hint), "{:?}", row(&m, 160));
    }
}

#[test]
fn the_settings_hint_keeps_quit_on_an_80_column_row_and_goes_just_after_it() {
    let hint = format!("s {}", tr("draw.h_settings"));
    let quit = format!("q {}", tr("draw.h_quit"));
    let keys = format!("? {}", tr("draw.h_keys"));
    let a = app();
    assert_eq!(tr("draw.h_settings"), "settings", "english row");
    let count = trf(
        "draw.footer_state",
        &[("state", tr("draw.state_mock")), ("n", "6")],
    );
    let hints = [
        "jk chan",
        "i say",
        "o pick",
        "m manage",
        "s settings",
        "? keys",
        "q quit",
    ];
    // 85 and up: all of it, the count too, every hint once
    let r = row(&a, 85);
    assert!(r.contains(&count), "{r:?}");
    for h in hints {
        assert_eq!(r.matches(h).count(), 1, "{h}: {r:?}");
    }
    // 78 to 84, which holds the 80 column terminal: every hint, the state's word, no count
    for w in 78..=84 {
        let r = row(&a, w);
        assert!(
            !r.contains(&count) && r.contains(tr("draw.state_mock")),
            "{w}: {r:?}"
        );
        for h in hints {
            assert!(r.contains(h), "{w}: {h}: {r:?}");
        }
    }
    // narrower: quit goes first, then this one, then the rest as before
    for w in 70..=77 {
        let r = row(&a, w);
        assert!(r.contains(&hint) && !r.contains(&quit), "{w}: {r:?}");
    }
    assert!(!row(&a, 69).contains(&hint), "{:?}", row(&a, 69));
    for w in 50..=160u16 {
        let r = row(&a, w);
        assert!(r.contains(&keys), "{w}: {r:?}");
        if r.contains(&quit) {
            assert!(r.contains(&hint), "{w}: quit without settings: {r:?}");
        }
        if r.contains(&hint) {
            for h in &hints[..4] {
                assert!(r.contains(h), "{w}: {h} lost to the settings hint: {r:?}");
            }
        }
    }
}

/// the message cursor's row is the terminal's twin of the other apps' message menu: each action's word
/// is bold in the colour the one shared map gives its kind, and what is not an action on the message
/// (moving, going back to live) is as it was.
#[test]
fn the_cursor_rows_action_words_are_bold_in_the_maps_colour() {
    action_words_wear_the_map(
        InputMode::Cursor,
        &CURSOR_ACTS,
        &[("jk", "draw.h_move"), ("G", "draw.h_live")],
    );
}

#[test]
fn the_user_cards_action_words_are_bold_in_the_maps_colour() {
    action_words_wear_the_map(InputMode::Card, &CARD_ACTS, &[("esc", "draw.h_close")]);
}

/// the footer of `mode`: each of `acts` is bold in the colour the shared map gives its id, each of
/// `plain` is an ordinary hint.
fn action_words_wear_the_map(mode: InputMode, acts: &[(&str, &str, &str)], plain: &[(&str, &str)]) {
    let mut a = app();
    a.mode = mode;
    action_words_wear_the_map_in(&a, acts, plain);
}

/// the same, on an app already set up (a menu open on the cursor).
fn action_words_wear_the_map_in(a: &App, acts: &[(&str, &str, &str)], plain: &[(&str, &str)]) {
    use ratatui::style::{Color, Modifier};
    let mut t = Terminal::new(TestBackend::new(200, 1)).unwrap();
    t.draw(|f| draw_footer(f, f.area(), a, 6, &[])).unwrap();
    let b = t.backend().buffer();
    let row: String = (0..200).map(|x| b[(x, 0)].symbol()).collect();
    // the cell of a hint's label: the first letter after `key `
    let label_at = |key: &str, label: &str| {
        let hint = format!("{key} {}", tr(label));
        let byte = row
            .find(&hint)
            .unwrap_or_else(|| panic!("{hint:?} is not in the row: {row:?}"));
        (row[..byte].chars().count() + key.chars().count() + 1) as u16
    };
    for &(key, label, id) in acts {
        // the map is core's to hold: its own test pins this port to the file, and this crate is
        // published on its own, so it reads nothing outside itself
        let kind = heatsync_core::menuact::kind(id)
            .unwrap_or_else(|| panic!("{id} is not an action of the map"));
        let want = match kind.slot() {
            "blue" => Color::Blue,
            "magenta" => Color::Magenta,
            "green" => Color::Green,
            "cyan" => Color::Cyan,
            "yellow" => Color::Yellow,
            "red" => Color::Red,
            "fg" => Color::White,
            slot => panic!("a slot this terminal does not know: {slot}"),
        };
        let cell = &b[(label_at(key, label), 0)];
        assert_eq!(cell.fg, want, "{id} ({})", kind.name());
        assert!(
            cell.modifier.contains(Modifier::BOLD),
            "{id}: the word is bold, colour is never the only sign"
        );
    }
    for &(key, label) in plain {
        let cell = &b[(label_at(key, label), 0)];
        assert_eq!(cell.fg, Color::White, "{label}");
        assert!(!cell.modifier.contains(Modifier::BOLD), "{label}");
    }
}

/// an emote to point the menu at, and whether the account's list already holds it
fn menu_on(mine: bool) -> App {
    let mut a = app();
    a.mode = InputMode::Cursor;
    let mut e =
        heatsync_core::emote::msg_ref("PogU", "https://cdn.example/7tv/01F/2x.webp", "7tv", false)
            .unwrap();
    e.id = "01F".into();
    if mine {
        a.inventory = vec![e.clone()];
    }
    a.emote_menu = Some(crate::emotemenu::Menu::stand_in(vec![e]));
    a
}

/// the emote menu's own row: the words that are the map's actions wear its colours (save and remove are its
/// `add_to_set` and `remove_from_set`), the way out is as before.
#[test]
fn the_emote_menus_action_words_are_bold_in_the_maps_colour() {
    // one that is not yours: save, no rename or remove
    let a = menu_on(false);
    let mut acts = EMOTE_ACTS.to_vec();
    acts.retain(|x| x.0 != "r");
    acts.push(("a", "draw.h_save", "add_to_set"));
    // favorites: pin and unpin are the map's own ids
    acts.push(("f", "draw.h_favorite", "pin"));
    action_words_wear_the_map_in(&a, &acts, &[("hl", "draw.h_move"), ("esc", "draw.h_close")]);
    // one that is: rename and remove, no save
    let a = menu_on(true);
    let mut acts = EMOTE_ACTS.to_vec();
    acts.push(("x", "draw.h_remove", "remove_from_set"));
    acts.push(("f", "draw.h_favorite", "pin"));
    action_words_wear_the_map_in(&a, &acts, &[("hl", "draw.h_move"), ("esc", "draw.h_close")]);
}

/// a hint for a key that would only say "you don't have that" is not on the row: rename and remove are for your own
/// emote, save is for one that is not (the site's and the desktop app's menu offer the same)
#[test]
fn the_emote_menu_offers_only_what_works_on_the_emote_it_points_at() {
    let theirs = row(&menu_on(false), 200);
    assert!(theirs.contains("a save"), "{theirs:?}");
    assert!(
        !theirs.contains("r rename") && !theirs.contains("x remove"),
        "{theirs:?}"
    );
    let mine = row(&menu_on(true), 200);
    assert!(
        mine.contains("r rename") && mine.contains("x remove"),
        "{mine:?}"
    );
    assert!(
        !mine.contains("a save") && !mine.contains("a add"),
        "{mine:?}"
    );
    // the rest is there either way, and the favorite word is the one the emote list's own footer says
    for r in [&theirs, &mine] {
        assert!(
            r.contains("y copy name") && r.contains("b block emote") && r.contains("f favorite"),
            "{r:?}"
        );
    }
}

/// the same key, the same word: `f` is "favorite" in the emote list's footer as in the menu's (it said "pin")
#[test]
fn the_emote_list_footer_says_favorite_for_f() {
    let mut a = app();
    a.mode = InputMode::Emotes;
    let r = row(&a, 200);
    assert!(r.contains("f favorite") && !r.contains("f pin"), "{r:?}");
}

#[test]
fn a_coloured_action_hint_is_still_dropped_whole() {
    let sp = |t: &'static str, s| Span::styled(t, s);
    let line = vec![
        sp(" tag ", palette::TAG),
        sp("r", palette::HEAD),
        sp(
            " reply  ",
            palette::act(heatsync_core::menuact::Kind::Reply),
        ),
        sp("b", palette::HEAD),
        sp(
            " block emote  ",
            palette::act(heatsync_core::menuact::Kind::Plain),
        ),
    ];
    let text = |v: Vec<Span>| v.iter().map(|s| s.content.to_string()).collect::<String>();
    assert_eq!(
        text(trim_hints(line.clone(), 40)),
        " tag r reply  b block emote  "
    );
    assert_eq!(text(trim_hints(line.clone(), 16)), " tag r reply  ");
    assert_eq!(text(trim_hints(line, 7)), " tag ");
}

#[test]
fn the_alert_usage_is_whole_beside_a_draft_on_an_80_column_row_in_every_language() {
    // a wrong `/alert` keeps what was typed, and the reply shares its row
    for lc in heatsync_core::i18n::LOCALES {
        let usage = heatsync_core::i18n::entries(lc)
            .into_iter()
            .find(|(k, _)| *k == "alert.usage")
            .map(|(_, v)| v)
            .unwrap();
        for draft in ["/alert pause x", "/alert add -c", "/alert del 99"] {
            let mut a = app();
            a.mode = InputMode::Insert;
            a.line.replace_range(0, 0, draft);
            a.status = Some(usage.to_string());
            let r = row(&a, 80);
            // a wide glyph's second cell reads as a space in the row text
            let bare = |t: &str| t.split_whitespace().collect::<String>();
            assert!(bare(&r).contains(&bare(usage)), "{lc} {draft:?}: {r:?}");
            assert!(r.contains(draft), "{lc} {draft:?}: {r:?}");
        }
    }
}

#[test]
fn the_box_with_no_tab_open_takes_a_command_and_its_lists_without_a_crash() {
    use crossterm::event::KeyCode;
    // a new install has no tab: the tour says to type /join in the box, which drew nothing of what was
    // typed, and the command list, the `:` list and tab completion each asked the focused tab's emotes by
    // index
    let mut a = app();
    a.channels.clear();
    a.emotes.clear();
    let key = |a: &mut App, c: KeyCode| {
        crate::input::handle_key(
            a,
            crossterm::event::KeyEvent::new(c, crossterm::event::KeyModifiers::NONE),
        );
    };
    let draw = |a: &App| {
        let mut t = Terminal::new(TestBackend::new(80, 12)).unwrap();
        t.draw(|f| crate::draw::ui(f, a)).unwrap();
    };
    key(&mut a, KeyCode::Char('i'));
    assert_eq!(a.mode, InputMode::Insert);
    for c in "/jo".chars() {
        key(&mut a, KeyCode::Char(c));
        draw(&a);
    }
    assert!(a.tab_pick.is_some(), "the command list is open");
    let foot = row(&a, 80);
    assert!(
        foot.contains("/jo"),
        "what is typed shows in the box: {foot:?}"
    );
    for _ in 0..3 {
        key(&mut a, KeyCode::Backspace);
    }
    for c in ":ka".chars() {
        key(&mut a, KeyCode::Char(c));
        draw(&a);
    }
    key(&mut a, KeyCode::Tab);
    draw(&a);
    assert_eq!(a.mode, InputMode::Insert);
}

/// `v` opens everything a line can do (reply, whisper, card, copy), so the key row names it — but only
/// where it is a command and there is a line to stand on.
#[test]
fn the_key_row_names_v_where_there_is_a_line_to_pick() {
    let v = format!("v {}", tr("draw.h_lines"));
    let line = heatsync_core::Message {
        platform: Platform::Twitch,
        user: "u".into(),
        text: "hi".into(),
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
    };
    let empty = app();
    assert!(!row(&empty, 160).contains(&v), "{:?}", row(&empty, 160));
    let mut a = app();
    a.channels[a.focus].system(line);
    let r = row(&a, 160);
    assert!(
        r.contains(&format!(
            "i {}  {v}  o {}",
            tr("draw.h_say"),
            tr("draw.h_pick")
        )),
        "{r:?}"
    );
    // on an 80 column terminal it stays: `q quit` is the one that gives way (q is on the keys screen)
    let r = row(&a, 80);
    assert!(
        r.contains(&v) && r.contains(&format!("? {}", tr("draw.h_keys"))),
        "{r:?}"
    );
    // typing: v is a letter, not a key
    let mut typing = app();
    typing.channels[typing.focus].system(a.channels[a.focus].messages[0].clone());
    typing.mode = InputMode::Insert;
    assert!(!row(&typing, 160).contains(&v), "{:?}", row(&typing, 160));
}

#[test]
fn a_kick_tab_is_its_name_alone_in_the_tab_bar_like_the_desktop_app() {
    let mut a = app();
    a.channels.clear();
    a.emotes.clear();
    a.channels.push(Channel::new("slug", Platform::Kick, 5));
    a.emotes.push(EmoteSet::new().into());
    let r = bar(&a, 80);
    assert!(r.contains(" slug │"), "{r:?}");
    assert!(!r.contains('·'), "no platform letter after a name: {r:?}");
}

fn signed_out_live() -> App {
    let mut a = app();
    a.feed = Feed::Live {
        rx: std::sync::mpsc::channel().1,
        start: std::time::Instant::now(),
        connected: true,
    };
    a.hs = None;
    a.mode = InputMode::Insert;
    a
}

// the site takes a feed post with no account, so the composer says what the feed is, not "read-only"
#[test]
fn signed_out_the_feed_composer_invites_a_post_and_never_says_read_only() {
    let mut a = signed_out_live();
    a.focus = crate::special::add(&mut a, TabKind::Feed);
    let r = row(&a, 200);
    assert!(!r.contains(tr("draw.readonly")), "{r:?}");
    assert!(r.contains(tr("draw.hint_feed")), "{r:?}");
}

// the open read socket is no way to send: a signed-out kick or youtube room says read-only before a line is typed,
// as twitch does, and not "type to chat" for an enter that is refused
#[test]
fn signed_out_kick_and_youtube_rooms_say_read_only_with_the_read_socket_open() {
    for platform in [Platform::Kick, Platform::Youtube] {
        let mut a = signed_out_live();
        a.channels.clear();
        a.emotes.clear();
        a.channels.push(Channel::new("room", platform, 5));
        a.emotes.push(EmoteSet::new().into());
        a.focus = 0;
        a.out = Some(std::sync::mpsc::channel().0);
        let r = row(&a, 200);
        assert!(r.contains(tr("draw.readonly")), "{platform:?}: {r:?}");
        // a way to send turns it back into a box
        a.special.web_token = true;
        let r = row(&a, 200);
        assert!(!r.contains(tr("draw.readonly")), "{platform:?}: {r:?}");
    }
}

// whispers are twitch's: they stay closed to someone with no login
#[test]
fn signed_out_whispers_stay_read_only() {
    let mut a = signed_out_live();
    a.focus = crate::special::add(&mut a, TabKind::Whispers);
    let r = row(&a, 200);
    assert!(r.contains(tr("draw.readonly")), "{r:?}");
}

#[test]
fn the_feed_hint_says_what_the_feed_is_and_how_to_change_the_view() {
    let h = tr("draw.hint_feed");
    assert!(
        h.starts_with("post to heatsync...") && h.contains("r replies"),
        "{h}"
    );
    assert!(!h.contains("everyone"), "the tab opens on follows: {h}");
    assert!(h.contains("/feed hot new"), "the views named: {h}");
}

#[test]
fn the_picker_footer_names_the_keys_of_its_mode() {
    let mut a = app();
    a.mode = InputMode::Pick;
    a.picker = Some(crate::picker::Picker::new(
        Some(crate::picker::demo()),
        false,
    ));
    let r = row(&a, 120);
    for want in ["jk move", "i type", "enter open", "+ merge", "esc close"] {
        assert!(r.contains(want), "normal: {want} in {r:?}");
    }
    // typing: the keys are letters, and esc steps back
    let key = |c| crossterm::event::KeyEvent::new(c, crossterm::event::KeyModifiers::NONE);
    a.picker
        .as_mut()
        .unwrap()
        .key(key(crossterm::event::KeyCode::Char('i')), 4);
    let r = row(&a, 120);
    for want in ["type filter", "enter open", "esc done"] {
        assert!(r.contains(want), "typing: {want} in {r:?}");
    }
    assert!(!r.contains("jk move") && !r.contains("esc close"), "{r:?}");
}

/// `p` plays the tab's stream: the key row names it while the tab is live, never otherwise.
#[test]
fn the_key_row_names_p_watch_only_while_the_tab_is_live() {
    let p = format!("p {}", tr("draw.h_watch"));
    let mut a = app();
    assert!(!row(&a, 160).contains(&p), "{:?}", row(&a, 160));
    let (plat, name) = {
        let (pl, n) = a.channels[a.focus].subs().next().expect("a leg");
        (pl, n.to_string())
    };
    a.live_tabs.mark(plat, &name, true);
    assert!(row(&a, 160).contains(&p), "{:?}", row(&a, 160));
    a.mode = InputMode::Insert;
    assert!(!row(&a, 160).contains(&p), "{:?}", row(&a, 160));
}

/// the cells of a one-row tab bar as (symbol, style).
fn bar_cells(a: &App, w: u16) -> Vec<(String, ratatui::style::Style)> {
    let mut t = Terminal::new(TestBackend::new(w, 1)).unwrap();
    t.draw(|f| draw_tabs(f, f.area(), a)).unwrap();
    let b = t.backend().buffer();
    (0..w)
        .map(|x| (b[(x, 0)].symbol().to_string(), b[(x, 0)].style()))
        .collect()
}

#[test]
fn every_tab_ends_in_a_white_line_and_a_tab_with_news_is_bold_like_the_desktop_app() {
    use ratatui::style::{Color, Modifier};
    let mut a = app();
    a.channels.clear();
    a.emotes.clear();
    for n in ["quiet_one", "busy_one"] {
        a.channels.push(Channel::new(n, Platform::Twitch, 5));
        a.emotes.push(EmoteSet::new().into());
    }
    a.channels[1].deliver(crate::sendmark::stand_in(
        Platform::Twitch,
        "busy_one",
        "bob",
        "hi",
        1,
    ));
    a.focus = 0;
    let cells = bar_cells(&a, 60);
    let seps: Vec<usize> = (0..cells.len()).filter(|&i| cells[i].0 == "│").collect();
    assert_eq!(seps.len(), 2, "one line after each tab: {cells:?}");
    assert!(seps.iter().all(|&i| cells[i].1.fg == Some(Color::White)));
    // the tab in front is reversed and bold, the one with news bold in white, a read one plain
    let at = |name: &str| {
        let line: String = cells.iter().map(|c| c.0.as_str()).collect();
        line.find(name)
            .map(|i| cells[line[..i].chars().count()].1)
            .unwrap()
    };
    let front = at("quiet_one");
    assert!(front
        .add_modifier
        .contains(Modifier::REVERSED | Modifier::BOLD));
    let news = at("busy_one");
    assert!(news.add_modifier.contains(Modifier::BOLD) && news.fg == Some(Color::White));
    a.focus = 1;
    let read = {
        let cells = bar_cells(&a, 60);
        let line: String = cells.iter().map(|c| c.0.as_str()).collect();
        cells[line.find("quiet_one").unwrap()].1
    };
    assert!(
        !read.add_modifier.contains(Modifier::BOLD),
        "a read tab is plain gray"
    );
    assert_eq!(read.fg, Some(crate::palette::READ));
}
