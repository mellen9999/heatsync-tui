//! `Kappa fog0` typed in the box on the pictures-at-the-cursor tiers (sixel, iterm2): the stack is one
//! picture, and it never ends on the screen's last row. a terminal (and tmux, which draws sixel itself)
//! leaves the cursor on the row BELOW a picture it just drew, and makes that row by scrolling the whole
//! screen when the picture ends on the last one: the box's two-row picture did exactly that, on every
//! write, so the screen crept up a row each time (and tmux's grid and the terminal's drifted apart).
//! the box stands one row taller there, its picture a row above the text row: the bar keeps the last row.

use crate::app::{App, InputMode};
use crate::emote::render::EmoteStore;
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::key::{KeyCode, KeyEvent};
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui::Terminal;

const W: u16 = 40;
const H: u16 = 8;
const STACK: &str = "u/Kappa\nu/fog0";

fn emote(name: &str, zero: bool) -> Emote {
    Emote {
        name: name.into(),
        url: format!("u/{name}"),
        provider: "7tv".into(),
        id: name.into(),
        animated: false,
        zero_width: zero,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    }
}

fn app(draft: &str, store: EmoteStore) -> App {
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Insert;
    a.focus = 0;
    a.emotes[0] = EmoteSet::from_list([emote("Kappa", false), emote("fog0", true)]).into();
    a.line.focus();
    for c in draft.chars() {
        a.line.key(KeyEvent::bare(KeyCode::Char(c)));
    }
    a.store = Some(store);
    a
}

fn ready(mut s: EmoteStore) -> EmoteStore {
    s.test_ready_sixel(STACK, &[60]);
    // the words alone are no picture: only the stack is asked for, as the main loop does
    s.begin_frame();
    s
}

/// one frame of the main loop's picture path: the real draw, then the sixels written after the text.
/// returns the text rows and every picture written as (first row, rows, column), 0-based.
fn frame(a: &App) -> (Vec<String>, Vec<(u16, u16, u16)>) {
    frame_at(a, W, H)
}

/// [`frame`] on a screen of `w` x `h`.
fn frame_at(a: &App, w: u16, h: u16) -> (Vec<String>, Vec<(u16, u16, u16)>) {
    let (rows, out) = frame_bytes(a, w, h);
    (rows, placed(&out))
}

/// [`frame_at`] with the bytes the pictures were written as.
fn frame_bytes(a: &App, w: u16, h: u16) -> (Vec<String>, Vec<u8>) {
    let store = a.store.as_ref().unwrap();
    store.begin_frame();
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let mut out = Vec::new();
    store.blit(Rect::new(0, 0, w, h), &mut out).unwrap();
    let rows = (0..h)
        .map(|y| {
            (0..w)
                .map(|x| t.backend().buffer()[(x, y)].symbol().to_string())
                .collect()
        })
        .collect();
    (rows, out)
}

/// where the bytes put pictures: the cursor move before each picture (a sixel, or an iterm2 inline image),
/// and how many rows it is tall (its raster height, or `height=`, over the 16px cells the test store lays
/// out on).
fn placed(out: &[u8]) -> Vec<(u16, u16, u16)> {
    let out = unwrapped(out);
    let text = String::from_utf8_lossy(&out);
    let mut found = Vec::new();
    let mut rest: &str = &text;
    loop {
        let (sixel, iterm) = (rest.find("\x1bP"), rest.find("\x1b]1337;File="));
        if let (Some(at), true) = (iterm, iterm < sixel || sixel.is_none()) {
            let (head, osc) = rest.split_at(at);
            let (row, col) = cursor_move(head);
            let end = osc.find('\x07').expect("the picture ends");
            let tall: u16 = osc[..end]
                .split(';')
                .find_map(|p| p.strip_prefix("height=")?.strip_suffix("px")?.parse().ok())
                .expect("a height");
            found.push((row - 1, tall.div_ceil(16), col - 1));
            rest = &osc[end + 1..];
            continue;
        }
        let Some(at) = sixel else { break };
        // the first cursor move since the last picture ended is where this one goes
        let (head, dcs) = rest.split_at(at);
        let (row, col) = cursor_move(head);
        let end = dcs.find("\x1b\\").expect("the picture ends");
        let tall = dcs[..end]
            .split('"')
            .nth(1)
            .unwrap()
            .split(';')
            .nth(3)
            .unwrap();
        let tall: u16 = tall.split('#').next().unwrap().parse().unwrap();
        found.push((row - 1, tall.div_ceil(16), col - 1));
        rest = &dcs[end + 2..];
    }
    found
}

/// the first cursor move (1-based row, column) in `head`: where the picture after it goes.
fn cursor_move(head: &str) -> (u16, u16) {
    head.split("\x1b[")
        .find_map(|c| {
            let (row, col) = c.split_once('H').map(|(m, _)| m)?.split_once(';')?;
            Some((row.parse::<u16>().ok()?, col.parse::<u16>().ok()?))
        })
        .expect("a cursor move before the picture")
}

/// would this picture's escape, written with the cursor on its first row, take the cursor off the row it ends
/// on? a sixel that ends its band with a graphics newline does (xterm and contour move the cursor down for
/// it), and so does an iterm2 image that is not asked to leave the cursor.
fn escape_moves_cursor(out: &[u8]) -> bool {
    let out = unwrapped(out);
    let text = String::from_utf8_lossy(&out);
    let sixel = text
        .split("\x1bP")
        .skip(1)
        .any(|d| d.split("\x1b\\").next().is_some_and(|d| d.ends_with('-')));
    let iterm = text.split("\x1b]1337;File=").skip(1).any(|d| {
        !d.split('\x07')
            .next()
            .unwrap_or("")
            .contains("doNotMoveCursor=1")
    });
    sixel || iterm
}

/// the terminals that leave the cursor on a picture's last row (emote/lastrow.rs), and tmux with a way around it: foot and the bare sixel
/// ones, foot around tmux, wezterm and iterm2, mlterm with 8452 on. the box's picture stands inside the bar.
fn inline_kinds() -> [(&'static str, EmoteStore); 5] {
    [
        (
            "tmux, passthrough on",
            EmoteStore::test_store(8, 16).test_in_tmux_passing(),
        ),
        ("sixel", EmoteStore::test_store(8, 16).test_flattening()),
        (
            "around tmux",
            EmoteStore::test_store(8, 16).test_around_tmux(),
        ),
        ("iterm2", EmoteStore::test_store(8, 16).test_iterm2()),
        ("mlterm", EmoteStore::test_store(8, 16).test_needing_8452()),
    ]
}

/// the terminals where a picture ending on the last row scrolls the screen: tmux drawing sixel itself
/// (measured), and a sixel terminal nobody checked. the box stands a row taller there, picture above.
fn lifted_kinds() -> [(&'static str, EmoteStore); 2] {
    [
        ("tmux", EmoteStore::test_store(8, 16).test_in_tmux()),
        ("unchecked", EmoteStore::test_store(8, 16).test_unchecked()),
    ]
}

#[test]
fn the_stack_sits_inside_the_bar_on_the_terminals_that_do_not_scroll() {
    for (name, store) in inline_kinds() {
        let a = app("hi Kappa fog0", ready(store));
        let (rows, out) = frame_bytes(&a, W, H);
        let pics = placed(&out);
        assert_eq!(pics.len(), 1, "{name}: one picture for the stack, {pics:?}");
        let (row, tall, col) = pics[0];
        // the picture ends on the window's last row, where the bar's text row is: it is IN the bar
        assert_eq!(row + tall, H, "{name}: {rows:#?}");
        // and at the word's place: the text row holds the draft up to it, at the picture's column
        let text = &rows[usize::from(H - 1)];
        let at = text.find("hi ").expect("the draft is on the last row") + 3;
        assert_eq!(
            usize::from(col),
            at,
            "{name}: the picture is at its word: {rows:#?}"
        );
        // the bar is the last row, nothing blank under it, and the emote's word is not spelled out above it
        assert!(!text.trim().is_empty(), "{name}: {rows:#?}");
        assert!(
            !rows.iter().any(|r| r.contains("Kapp")),
            "{name}: no dim words under the picture: {rows:#?}"
        );
        // nothing the picture writes takes the cursor off its last row, so nothing scrolls
        assert!(
            !escape_moves_cursor(&out),
            "{name}: a picture's escape moves the cursor"
        );
    }
}

#[test]
fn the_stack_is_lifted_a_row_where_a_picture_on_the_last_row_scrolls() {
    for (name, store) in lifted_kinds() {
        let a = app("Kappa fog0", ready(store));
        let (rows, pics) = frame(&a);
        assert_eq!(pics.len(), 1, "{name}: one picture for the stack, {pics:?}");
        let (row, tall, _) = pics[0];
        assert!(
            row + tall < H,
            "{name}: the picture ends on row {} of {H}, so the terminal scrolls the screen to put its cursor below it: {rows:#?}",
            row + tall
        );
        // the picture is lifted a row: the box is the block plus its text row, which is the window's last
        // row and shows the words under the picture, so nothing is blank under the box
        assert_eq!(row + tall, H - 1, "{name}: {rows:#?}");
        // and the words are the draft's, whole: a picture narrower than its word never cuts the word short
        assert!(
            rows[usize::from(H - 1)].contains("Kappa fog0"),
            "{name}: {rows:#?}"
        );
    }
}

/// the bytes with every `DCS tmux;` passthrough opened: what tmux hands the outer terminal (its escapes are
/// doubled inside, and the first lone ST ends it).
fn unwrapped(out: &[u8]) -> Vec<u8> {
    let mut got = Vec::new();
    let mut i = 0;
    while i < out.len() {
        if out[i..].starts_with(b"\x1bPtmux;") {
            i += 7;
            while i < out.len() {
                match (out[i], out.get(i + 1)) {
                    (0x1b, Some(0x1b)) => {
                        got.push(0x1b);
                        i += 2;
                    }
                    (0x1b, Some(b'\\')) => {
                        i += 2;
                        break;
                    }
                    (c, _) => {
                        got.push(c);
                        i += 1;
                    }
                }
            }
        } else {
            got.push(out[i]);
            i += 1;
        }
    }
    got
}

#[test]
fn inside_tmux_with_passthrough_the_picture_goes_around_tmux_onto_the_bar() {
    let a = app(
        "hi Kappa fog0",
        ready(EmoteStore::test_store(8, 16).test_in_tmux_passing()),
    );
    let (rows, out) = frame_bytes(&a, W, H);
    let text = String::from_utf8_lossy(&out);
    // tmux never sees a picture: every sixel is inside a passthrough, behind the pad that lets tmux draw first
    assert_eq!(text.matches("\x1bPtmux;").count(), 1, "{text:?}");
    let pad = text.find('\0').expect("behind the pad");
    assert!(text.find("\x1bPtmux;").unwrap() > pad, "{text:?}");
    // the picture ends on the window's last row, at its word's column, and the bar holds the draft
    let pics = placed(&unwrapped(&out));
    assert_eq!(pics.len(), 1, "{pics:?}");
    let (row, tall, col) = pics[0];
    assert_eq!(row + tall, H, "{rows:#?}");
    let bar = &rows[usize::from(H - 1)];
    assert_eq!(usize::from(col), bar.find("hi ").unwrap() + 3, "{rows:#?}");
    assert!(bar.starts_with("hi "), "{rows:#?}");
    assert!(!escape_moves_cursor(&unwrapped(&out)), "{text:?}");
    assert!(
        !rows.iter().any(|r| r.contains("Kapp")),
        "no words above the bar: {rows:#?}"
    );
}

#[test]
fn a_pane_the_terminal_is_not_showing_gets_no_picture_and_is_asked_again() {
    if std::env::var_os("TMUX_PANE").is_some() {
        return; // the offset would be asked of the real tmux around this test
    }
    let mut s = EmoteStore::test_store(8, 16).test_in_tmux_passing();
    s.forget_pane_offset();
    let a = app("hi Kappa fog0", ready(s));
    let (_, out) = frame_bytes(&a, W, H);
    assert!(
        !String::from_utf8_lossy(&out).contains("\x1bP"),
        "no place to draw into: nothing written, and never to tmux"
    );
}

#[test]
fn a_sixel_never_ends_its_last_band_with_a_graphics_newline() {
    let mut s = EmoteStore::test_store(8, 16).test_flattening();
    s.test_ready_sixel(STACK, &[60]);
    let a = app("Kappa fog0", s);
    let (_, out) = frame_bytes(&a, W, H);
    assert!(!out.is_empty());
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("\x1bP"), "a sixel was written");
    assert!(!escape_moves_cursor(&out), "{text:?}");
    // the middle bands keep theirs: only the last goes
    assert!(text.contains('-'), "{text:?}");
}

#[test]
fn a_box_without_a_picture_is_one_row_on_the_last_row() {
    let store = ready(EmoteStore::test_store(8, 16).test_flattening());
    let (rows, pics) = frame(&app("Kappa", store));
    assert!(pics.is_empty());
    assert!(rows[usize::from(H - 1)].contains("Kappa"), "{rows:#?}");
}

#[test]
fn tiers_that_draw_in_cells_keep_the_box_on_the_last_row() {
    // halfblocks (and kitty, whose picture is placeholder cells) never move the cursor
    let mut s = EmoteStore::test_store(8, 16);
    s.test_ready(STACK, 4, &[60]);
    s.begin_frame();
    let (rows, _) = frame(&app("Kappa fog0", s));
    // the box is the last row: the picture's cells (or the words) are on it, not a blank row
    assert!(
        rows[usize::from(H - 1)].chars().any(|c| c != ' '),
        "{rows:#?}"
    );
}

/// the text rows of one frame at `w` x `h` (no pictures written).
fn grid(a: &App, w: u16, h: u16) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| t.backend().buffer()[(x, y)].symbol().to_string())
                .collect()
        })
        .collect()
}

#[test]
fn the_box_sits_on_the_last_row_in_every_mode_and_draft() {
    // halfblocks draw pictures in cells and never move the cursor; sixel is checked below
    let cells = || {
        let mut s = EmoteStore::test_store(8, 16);
        s.test_ready(STACK, 4, &[60]);
        s.begin_frame();
        s
    };
    let cases: [(&str, bool, &str, &str); 5] = [
        ("normal mode", false, "", ""),
        ("insert, empty draft", true, "", ""),
        ("insert, text", true, "hello there", "hello there"),
        ("insert, an emote", true, "Kappa", ""),
        (
            "insert, a two-line draft",
            true,
            "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk",
            "kkkk",
        ),
    ];
    for (w, h) in [(40u16, 8u16), (80, 24), (120, 60)] {
        for (name, insert, draft, want) in cases {
            let mut a = app(draft, cells());
            if !insert {
                a.mode = InputMode::Normal;
            }
            let rows = grid(&a, w, h);
            let last = &rows[usize::from(h - 1)];
            assert!(
                !last.trim().is_empty(),
                "{name} at {w}x{h}: the box is not on the last row, the window ends in a gap: {rows:#?}"
            );
            if !want.is_empty() {
                assert!(
                    last.contains(want),
                    "{name} at {w}x{h}: the draft's last row is the window's last row: {rows:#?}"
                );
            }
        }
    }
}

#[test]
fn pressing_i_and_typing_never_moves_the_bar_or_leaves_a_gap_under_it() {
    // sixel and tmux leave a blank row only while a picture is in the box, never for a plain draft
    for store in [
        EmoteStore::test_store(8, 16).test_flattening(),
        EmoteStore::test_store(8, 16).test_in_tmux(),
    ] {
        let store = ready(store);
        let mut a = app("", store);
        a.mode = InputMode::Normal;
        let (before, _) = frame(&a);
        a.mode = InputMode::Insert;
        let (empty, _) = frame(&a);
        for c in "hi".chars() {
            a.line.key(KeyEvent::bare(KeyCode::Char(c)));
        }
        let (typed, pics) = frame(&a);
        assert!(pics.is_empty());
        let last = usize::from(H - 1);
        for (name, rows) in [("normal", &before), ("empty", &empty), ("typed", &typed)] {
            assert!(!rows[last].trim().is_empty(), "{name}: {rows:#?}");
        }
        assert!(typed[last].contains("hi"), "{typed:#?}");
    }
}

/// one tab on twitch, kick and youtube (`[T] [K] [Y]`, the line going to twitch), with twitch's and kick's logos built:
/// where pictures draw, the first two chips are pictures.
fn merged(store: EmoteStore) -> App {
    use crate::emote::{logo, render::mark_key};
    use heatsync_core::Platform;
    let mut store = ready(store);
    for p in [Platform::Twitch, Platform::Kick] {
        store.test_ready_sixel(&mark_key(logo::url(p)), &[100]);
    }
    let mut a = app("", store);
    a.channels[0].extra = vec![
        (Platform::Kick, "x_7".into()),
        (Platform::Youtube, "x7live".into()),
    ];
    a.channels[0].send = Default::default();
    a.mode = InputMode::Normal;
    a
}

/// the reports "on tui when i push i to input my tabs go like above the screen and dont come back" and "when i push
/// i to insert its moving up a line the input bar so theres a gap on bottom": a picture that ends on the screen's
/// last row scrolls the whole screen on the terminals that write pictures at the cursor, and the box's row IS the
/// last row. the chips' logos got a blank row under them to dodge it, which moved the bar up a line. now those
/// terminals keep the chips' letters: no picture on the last row, no blank row, the bar where it always is.
#[test]
fn pressing_i_on_a_merged_tab_keeps_the_bar_on_the_last_row_with_letter_chips() {
    for (name, store) in [
        ("sixel", EmoteStore::test_store(8, 16).test_flattening()),
        ("tmux", EmoteStore::test_store(8, 16).test_in_tmux()),
    ] {
        let mut a = merged(store);
        let (normal, none) = frame(&a);
        assert!(none.is_empty(), "{name}: no chips before i: {none:?}");
        assert!(!normal[usize::from(H - 1)].trim().is_empty(), "{name}");
        a.mode = InputMode::Insert;
        let (rows, pics) = frame(&a);
        assert!(pics.is_empty(), "{name}: letters, no logo: {rows:#?}");
        assert!(
            rows[usize::from(H - 1)].contains("[T] [K] [Y]"),
            "{name}: the chips stand on the last row: {rows:#?}"
        );
        // esc inside the box (vi's normal mode, still the box: "NORMAL [T] [K] [Y]")
        a.line.key(KeyEvent::bare(KeyCode::Esc));
        let (rows, pics) = frame(&a);
        assert!(pics.is_empty(), "{name} normal: {rows:#?}");
        assert!(
            rows[usize::from(H - 1)].contains("[T] [K] [Y]"),
            "{name} normal: {rows:#?}"
        );
        // and back: the bar is on the last row again
        a.mode = InputMode::Normal;
        let (rows, _) = frame(&a);
        assert!(
            !rows[usize::from(H - 1)].trim().is_empty(),
            "{name}: {rows:#?}"
        );
    }
}

/// where pictures are cells (kitty, halfblocks) the chips keep their logos and the bar keeps the last row
#[test]
fn cell_drawn_chips_keep_the_last_row_too() {
    let mut a = merged(EmoteStore::test_store(8, 16));
    a.mode = InputMode::Insert;
    let (rows, _) = frame(&a);
    assert!(
        !rows[usize::from(H - 1)].trim().is_empty(),
        "the box is the last row: {rows:#?}"
    );
}

/// a screen too short for anything: the chips stay letters and no picture is written
#[test]
fn a_short_screen_writes_no_picture_for_the_chips() {
    for store in [
        EmoteStore::test_store(8, 16).test_flattening(),
        EmoteStore::test_store(8, 16).test_in_tmux(),
    ] {
        let mut a = merged(store);
        a.mode = InputMode::Insert;
        for h in 1..=4 {
            let (rows, pics) = frame_at(&a, W, h);
            assert!(pics.is_empty(), "{h} rows: {rows:#?}");
        }
    }
}

/// the net under the layout: where a picture on the last row scrolls the screen, whatever is queued, a sixel
/// that ends on the last row is not written, one above it is. where nothing scrolls it is written there.
#[test]
fn a_picture_queued_to_end_on_the_last_row_is_written_only_where_it_does_not_scroll() {
    let all = lifted_kinds()
        .into_iter()
        .map(|(n, s)| (n, s, false))
        .chain(inline_kinds().into_iter().map(|(n, s)| (n, s, true)));
    for (name, store, written) in all {
        let store = ready(store);
        let area = Rect::new(0, 0, W, H);
        let write = |y: u16| {
            store.begin_frame();
            store.queue_blit(
                Rect::new(0, y, 2, 2),
                STACK,
                false,
                ratatui::style::Color::Reset,
            );
            let mut out = Vec::new();
            store.blit(area, &mut out).unwrap();
            out
        };
        assert_eq!(
            !write(H - 2).is_empty(),
            written,
            "{name}: rows H-2..H end on the last row"
        );
        assert!(
            !write(H - 3).is_empty(),
            "{name}: one row above it is written"
        );
    }
}

/// the bar is the window's last row in every mode and every key: before `i`, after `i`, after typing, after esc,
/// after `i` again, on a plain tab and a merged one (chips), at several sizes, with the tab bar on each side and
/// with the `:` emote list open, on every kind of terminal. no blank row under it, no picture ending on it.
#[test]
fn the_bar_stays_on_the_last_row_through_i_typing_esc_and_i_again() {
    use crate::config::TabPos;
    type Make = fn() -> EmoteStore;
    let kinds: [(&str, Make); 7] = [
        ("sixel", || EmoteStore::test_store(8, 16).test_flattening()),
        ("around tmux", || {
            EmoteStore::test_store(8, 16).test_around_tmux()
        }),
        ("iterm2", || EmoteStore::test_store(8, 16).test_iterm2()),
        ("mlterm", || {
            EmoteStore::test_store(8, 16).test_needing_8452()
        }),
        ("tmux", || EmoteStore::test_store(8, 16).test_in_tmux()),
        ("unchecked", || {
            EmoteStore::test_store(8, 16).test_unchecked()
        }),
        ("cells", || EmoteStore::test_store(8, 16)),
    ];
    for (kind, make) in kinds {
        // the terminals that leave the cursor on a picture's last row draw the box's picture inside the bar;
        // tmux drawing sixel itself and a terminal nobody checked keep it a row above
        let inline = matches!(kind, "sixel" | "around tmux" | "iterm2" | "mlterm");
        for merged_tab in [false, true] {
            for (pn, pos) in [
                ("top", TabPos::Top),
                ("bottom", TabPos::Bottom),
                ("left", TabPos::Left),
                ("right", TabPos::Right),
            ] {
                for strip in [false, true] {
                    for (w, h) in [(40u16, 8u16), (80, 24), (120, 50)] {
                        let mut store = ready(make());
                        {
                            use crate::emote::{logo, render::mark_key};
                            for p in [
                                heatsync_core::Platform::Twitch,
                                heatsync_core::Platform::Kick,
                            ] {
                                store.test_ready_sixel(&mark_key(logo::url(p)), &[100]);
                            }
                        }
                        let mut a = if merged_tab {
                            merged(store)
                        } else {
                            let mut a = app("", store);
                            a.mode = InputMode::Normal;
                            a
                        };
                        a.tab_pos = pos;
                        let at =
                            format!("{kind} merged={merged_tab} tabs={pn} strip={strip} {w}x{h}");
                        let last = usize::from(h - 1);
                        let check = |a: &App, step: &str, typed: &str| -> usize {
                            let (rows, out) = frame_bytes(a, w, h);
                            let pics = placed(&out);
                            // no picture's escape moves the cursor off the row it ends on, so none scrolls
                            assert!(
                                !escape_moves_cursor(&out),
                                "{at} {step}: a picture's escape would scroll"
                            );
                            assert!(
                                !rows[last].trim().is_empty(),
                                "{at} {step}: the window ends in a blank row: {rows:#?}"
                            );
                            if !typed.is_empty() {
                                assert!(
                                    rows[last].contains(typed),
                                    "{at} {step}: the draft is not on the last row: {rows:#?}"
                                );
                            }
                            // cell tiers never move the cursor: no sixel is written for them
                            let n = pics.len();
                            for (row, tall, col) in pics.into_iter().filter(|_| kind != "cells") {
                                if inline {
                                    // inside the bar: the picture ends on the bar's own text row, the
                                    // window's last, at the word's column, and the row is the draft
                                    assert_eq!(
                                        row + tall,
                                        h,
                                        "{at} {step}: the picture is not inside the bar: {rows:#?}"
                                    );
                                    let text = &rows[last];
                                    // the picture's own cells (blank, no break) are on the bar's text
                                    // row at its column; while the draft's start is in view ("hi "), the
                                    // picture follows it
                                    let cells = text.chars().position(|c| c == '\u{a0}');
                                    assert_eq!(
                                        cells,
                                        Some(usize::from(col)),
                                        "{at} {step}: the picture is not on the bar's cells: {rows:#?}"
                                    );
                                    if let Some(i) = text.find("hi ") {
                                        assert_eq!(
                                            text[..i].chars().count() + 3,
                                            usize::from(col),
                                            "{at} {step}: the picture is not at its word: {rows:#?}"
                                        );
                                    }
                                } else {
                                    assert!(
                                        row + tall < h,
                                        "{at} {step}: a picture ends on the last row: {rows:#?}"
                                    );
                                }
                            }
                            n
                        };
                        let press = |a: &mut App, c: crossterm::event::KeyCode| {
                            crate::input::handle_key(a, crossterm::event::KeyEvent::from(c));
                        };
                        let word = if strip { "/jo" } else { "hi" };
                        check(&a, "before i", "");
                        press(&mut a, crossterm::event::KeyCode::Char('i'));
                        assert_eq!(a.mode, InputMode::Insert, "{at}");
                        check(&a, "after i", "");
                        for c in word.chars() {
                            press(&mut a, crossterm::event::KeyCode::Char(c));
                        }
                        check(&a, "typed", word);
                        assert_eq!(a.tab_pick.is_some(), strip, "{at}: the list");
                        if !strip {
                            for c in " Kappa fog0 ".chars() {
                                press(&mut a, crossterm::event::KeyCode::Char(c));
                            }
                            let pictures = check(&a, "an emote in the draft", "");
                            if kind != "cells" {
                                assert!(pictures > 0, "{at}: the emote stays a picture");
                            }
                            let rows = grid(&a, w, h);
                            assert!(
                                rows[last].contains("hi"),
                                "{at}: the text row keeps the draft: {rows:#?}"
                            );
                        }
                        press(&mut a, crossterm::event::KeyCode::Esc);
                        check(&a, "esc in the box", "");
                        press(&mut a, crossterm::event::KeyCode::Esc);
                        check(&a, "esc out", "");
                        press(&mut a, crossterm::event::KeyCode::Char('i'));
                        assert_eq!(a.mode, InputMode::Insert, "{at}");
                        check(&a, "i again", "");
                    }
                }
            }
        }
    }
}

#[test]
fn tmux_that_will_not_pass_pictures_keeps_the_box_lifted_and_the_app_says_how_to_change_it() {
    let off = EmoteStore::test_store(8, 16).test_in_tmux();
    assert!(off.lifts_box() && off.wants_passthrough());
    let on = EmoteStore::test_store(8, 16).test_in_tmux_passing();
    assert!(!on.lifts_box() && !on.wants_passthrough());
    // a terminal that draws inline has nothing to ask tmux for
    let foot = EmoteStore::test_store(8, 16).test_flattening();
    assert!(!foot.lifts_box() && !foot.wants_passthrough());
}

/// the picture bytes of one frame (sixels, whole or around tmux).
fn sixels(out: &[u8]) -> usize {
    String::from_utf8_lossy(&unwrapped(out))
        .matches("\x1bP")
        .count()
}

/// a second key typed after an emote that did not move writes no picture at all: nothing is wiped, nothing
/// is written again, so nothing flashes. the same on a bare terminal (foot) and around tmux, with the
/// bar's row written by every key (and repainted by tmux where it keeps the pictures).
#[test]
fn a_key_typed_after_an_emote_that_stays_writes_no_picture() {
    for (name, store, tmux) in [
        (
            "foot",
            ready(EmoteStore::test_store(8, 16).test_flattening()),
            false,
        ),
        (
            "tmux, passthrough on",
            ready(EmoteStore::test_store(8, 16).test_in_tmux_passing()),
            true,
        ),
    ] {
        let mut a = app("hi Kappa fog0 ", store);
        let (_, first) = frame_bytes(&a, W, H);
        assert_eq!(sixels(&first), 1, "{name}: drawn once");
        // a frame that only echoes a key is not wrapped in synchronized output (main.rs)
        a.store.as_ref().unwrap().frame_synced(false);
        for (n, c) in "abc".chars().enumerate() {
            a.line.key(KeyEvent::bare(KeyCode::Char(c)));
            if tmux {
                // the cell the key wrote, past the picture
                a.store
                    .as_ref()
                    .unwrap()
                    .cells_written(&[(20 + n as u16, H - 1)]);
            }
            let (_, out) = frame_bytes(&a, W, H);
            assert_eq!(sixels(&out), 0, "{name}: key {n} wrote a picture again");
        }
        if tmux {
            let store = a.store.as_ref().unwrap();
            assert!(store.box_standing());
            // a synchronized frame is repainted by tmux when it ends, the bar's row with it: written again
            store.frame_synced(true);
            store.cells_written(&[(30, H - 1)]);
            let (_, out) = frame_bytes(&a, W, H);
            assert_eq!(sixels(&out), 1, "{name}: a repainted row wipes it");
        }
    }
}
