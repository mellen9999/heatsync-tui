use super::*;
use crate::emote::render::{badge_key, EmoteStore};
use crate::layout::{layout_message, Look};
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::Platform;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn msg(text: &str, stripe: bool) -> Message {
    let mut m = Message {
        platform: Platform::Twitch,
        user: "u".into(),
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
    };
    m.extra.stripe = stripe;
    m
}

fn kappa() -> EmoteSet {
    EmoteSet::from_list([Emote {
        name: "Kappa".into(),
        url: "u/Kappa".into(),
        provider: "7tv".into(),
        id: "Kappa".into(),
        animated: false,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    }])
}

fn look(on: bool) -> Look<'static> {
    Look {
        zebra: on,
        ..Look::default()
    }
}

#[test]
fn only_a_plain_line_whose_turn_it_is_sits_on_a_stripe() {
    let me = ["me".to_string()];
    assert!(striped(
        &msg("hi", true),
        crate::layout::Names::all(&me),
        true
    ));
    assert!(
        !striped(&msg("hi", false), crate::layout::Names::all(&me), true),
        "not its turn"
    );
    assert!(
        !striped(&msg("hi", true), crate::layout::Names::all(&me), false),
        "zebra=off"
    );
    assert!(
        !striped(&msg("hi @me", true), crate::layout::Names::all(&me), true),
        "a ping has its fill"
    );
    let mut first = msg("hi", true);
    first.extra.first = true;
    assert!(
        !striped(&first, crate::layout::Names::all(&me), true),
        "a first message has its fill"
    );
    let mut gone = msg("hi", true);
    gone.gone = Some("deleted".into());
    assert!(
        striped(&gone, crate::layout::Names::all(&me), true),
        "a removed line keeps its stripe"
    );
}

#[test]
fn every_row_of_one_message_wears_the_one_stripe() {
    let long = "word ".repeat(30);
    let rows = layout_message(
        &msg(&long, true),
        EmoteSet::none(),
        EmoteMode::Text,
        40,
        &look(true),
    );
    assert!(rows.len() > 1);
    assert!(rows.iter().all(|r| is_stripe(&r.line.style)));
    let plain = layout_message(
        &msg(&long, false),
        EmoteSet::none(),
        EmoteMode::Text,
        40,
        &look(true),
    );
    assert!(plain.iter().all(|r| !is_stripe(&r.line.style)));
}

#[test]
fn zebra_off_lays_out_exactly_as_before() {
    let a = layout_message(
        &msg("hello there", true),
        EmoteSet::none(),
        EmoteMode::Text,
        40,
        &look(false),
    );
    let b = layout_message(
        &msg("hello there", false),
        EmoteSet::none(),
        EmoteMode::Text,
        40,
        &look(false),
    );
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!((&x.line, x.h), (&y.line, y.h));
    }
}

/// a reply's context row (the dim line above it) is off the stripe, on the plain background, in the
/// normal dim gray; its own rows wear the stripe.
#[test]
fn a_replys_context_row_has_no_stripe_and_its_own_row_has() {
    let rows = |stripe| {
        let mut m = msg("yes", stripe);
        m.reply_to = Some("bob".into());
        layout_message(&m, EmoteSet::none(), EmoteMode::Text, 40, &look(true))
    };
    let on = rows(true);
    assert_eq!(on.len(), 2);
    assert!(!is_stripe(&on[0].line.style), "the context row");
    assert_eq!(on[0].line.style.bg, None);
    assert!(on[0]
        .line
        .spans
        .iter()
        .all(|s| s.style.fg == Some(palette::READ)));
    assert!(is_stripe(&on[1].line.style), "the reply's own row");
    let off = rows(false);
    assert!(off.iter().all(|r| !is_stripe(&r.line.style)));
    assert_eq!(off[0].line.spans[0].style.fg, Some(palette::READ));
}

/// a message that answers nothing wears the stripe on every row, as before.
#[test]
fn a_message_that_is_no_reply_is_striped_from_its_first_row() {
    let rows = layout_message(
        &msg("hello", true),
        EmoteSet::none(),
        EmoteMode::Text,
        40,
        &look(true),
    );
    assert_eq!(rows.len(), 1);
    assert!(is_stripe(&rows[0].line.style));
}

/// the message drawn on a 40x6 screen through the real draw path.
fn draw(m: &Message, store: &EmoteStore, on: bool) -> ratatui::buffer::Buffer {
    let mode = EmoteMode::Term(store);
    let rows = layout_message(m, &kappa(), mode, 40, &look(on));
    let mut t = Terminal::new(TestBackend::new(40, 6)).unwrap();
    t.draw(|f| {
        let area = f.area();
        let mut y = 0;
        for r in rows {
            crate::draw::draw_planned(f, mode, area, y, r.line, &r.places, r.h);
            y += r.h;
        }
    })
    .unwrap();
    t.backend().buffer().clone()
}

#[test]
fn a_stripe_runs_the_full_width_over_both_rows_of_an_emote_block() {
    let mut store = EmoteStore::test_store(8, 16);
    store.test_ready("u/Kappa", 4, &[100]);
    let buf = draw(&msg("Kappa hi", true), &store, true);
    let want = style(EmoteMode::Term(&store)).bg;
    for y in 0..2 {
        for x in 0..40 {
            assert_eq!(buf[(x, y)].bg, want.unwrap(), "({x},{y})");
        }
    }
    assert_ne!(buf[(0, 2)].bg, want.unwrap(), "and nothing below the block");
}

#[test]
fn zebra_off_draws_the_same_cells_whatever_the_stripe_bit() {
    let mut store = EmoteStore::test_store(8, 16);
    store.test_ready("u/Kappa", 4, &[100]);
    let (a, b) = (
        draw(&msg("Kappa hi", true), &store, false),
        draw(&msg("Kappa hi", false), &store, false),
    );
    assert_eq!(a, b);
}

#[test]
fn a_sixel_picture_on_a_stripe_needs_no_copy_of_its_own() {
    // its see-through pixels let the stripe show, so one picture serves every row
    let mut store = EmoteStore::test_store(8, 16).test_flattening();
    store.test_ready("u/Kappa", 4, &[100]);
    let rows = layout_message(
        &msg("Kappa", true),
        &kappa(),
        EmoteMode::Term(&store),
        40,
        &look(true),
    );
    assert_eq!(rows[0].places[0].key, "u/Kappa");
}

#[test]
fn a_tier_that_blends_alpha_needs_no_copy() {
    let mut store = EmoteStore::test_store(8, 16); // not sixel
    store.test_ready("u/Kappa", 4, &[100]);
    let rows = layout_message(
        &msg("Kappa", true),
        &kappa(),
        EmoteMode::Term(&store),
        40,
        &look(true),
    );
    assert_eq!(rows[0].places[0].key, "u/Kappa");
}

#[test]
fn a_badge_on_a_stripe_asks_for_the_stripe_copy_and_stays_a_badge_key() {
    let url = "https://static-cdn.jtvnw.net/badges/v1/x/2";
    let k = crate::emote::render::under_key(&badge_key(url), [68, 68, 68]);
    assert!(
        crate::emote::render::is_badge_key(&k),
        "still drawn one row tall"
    );
    assert_eq!(crate::emote::render::split_big(&k).1, 1);
}

#[test]
fn flattening_puts_a_transparent_pixel_exactly_on_the_stripe() {
    let mut img = image::RgbaImage::from_pixel(2, 1, image::Rgba([200, 10, 10, 0]));
    img.put_pixel(1, 0, image::Rgba([200, 10, 10, 255]));
    crate::emote::render::flatten_onto(&mut img, STRIPE_PX);
    assert_eq!(img.get_pixel(0, 0).0, [68, 68, 68, 255]);
    assert_eq!(img.get_pixel(1, 0).0, [200, 10, 10, 255]);
}

#[test]
fn the_stripe_style_is_a_stripe_and_nothing_else_is() {
    assert!(is_stripe(&style(EmoteMode::Text)));
    let console = Style::new()
        .bg(Color::Black)
        .add_modifier(Modifier::SLOW_BLINK);
    assert!(is_stripe(&console));
    assert!(!is_stripe(&Style::new().bg(Color::Black)));
    assert!(!is_stripe(&Style::new().bg(palette::FILL_TEAL)));
}

#[test]
fn a_red_row_is_never_on_the_stripe_a_green_one_is() {
    use heatsync_core::runs::Run;
    use heatsync_core::{Note, NoteKind};
    let me = [];
    let mut timeout = msg("", true);
    timeout.note = Some(Note {
        kind: NoteKind::Mod,
        what: "timed out for 60s".into(),
    });
    assert!(
        !striped(&timeout, crate::layout::Names::all(&me), true),
        "a single timeout line is red"
    );
    let mut banned = msg("", true);
    banned.extra.run = Some(Box::new(Run::new("a", "a banned", true)));
    banned
        .extra
        .run
        .as_mut()
        .unwrap()
        .add(&Run::new("b", "b banned", true));
    assert!(
        !striped(&banned, crate::layout::Names::all(&me), true),
        "a run with a ban is red"
    );
    let mut timeouts = msg("", true);
    timeouts.extra.run = Some(Box::new(Run::new("a", "a out", false)));
    timeouts
        .extra
        .run
        .as_mut()
        .unwrap()
        .add(&Run::new("b", "b out", false));
    assert!(
        striped(&timeouts, crate::layout::Names::all(&me), true),
        "all timeouts read green: they keep the stripe"
    );
}

#[test]
fn tmux_on_the_console_is_the_console_and_tmux_around_a_terminal_is_not() {
    use crate::tmuxenv::pretend_client;
    // the bare console says so in TERM; inside tmux the client says it
    {
        let _c = pretend_client("linux", "/dev/tty1");
        assert!(console_now());
    }
    // a terminal around tmux, and tmux with nobody attached (the screen is gone)
    {
        let _c = pretend_client("xterm-kitty", "/dev/pts/2");
        assert!(!console_now());
    }
    {
        let _c = crate::tmuxenv::pretend_facts(crate::tmuxenv::parse(""));
        assert!(!console_now());
    }
    // no tmux at all: TERM decides (a test's TERM is never the console)
    assert!(!console_now());
}

#[test]
fn term_names_the_console_only_outside_tmux() {
    assert!(term_names_console(false, "linux"));
    assert!(!term_names_console(false, "xterm-256color"));
    // a tmux server started on the console keeps TERM=linux for every client after it
    assert!(!term_names_console(true, "linux"));
}

#[test]
fn a_foot_client_wins_over_a_term_of_linux_and_a_console_tty_wins_over_any_name() {
    use crate::tmuxenv::{parse, pretend_facts};
    // the session's TERM says linux (tmux's default-terminal), the client is foot on a pty
    let _foot = pretend_facts(parse("foot|foot(1.16)|sixel|1|external|on|/dev/pts/3"));
    assert!(!console_now());
    assert!(!is_stripe_blink(&style(EmoteMode::Text)));
    // a client on a console tty is the console, whatever name it gives
    let _tty = pretend_facts(parse("|||1|external|on|/dev/tty2"));
    assert!(console_now());
    assert!(is_stripe_blink(&style(EmoteMode::Text)));
}

fn is_stripe_blink(s: &Style) -> bool {
    s.add_modifier.contains(Modifier::SLOW_BLINK)
}

/// the time of a striped row is #bcbcbc (#808080 sinks into #444444); on a black row it stays #808080
#[test]
fn the_stamp_lifts_to_the_lighter_gray_on_a_stripe_only() {
    use crate::palette::{READ, READ_STRIPE};
    let set = EmoteSet::default();
    let stamp_of = |stripe: bool| {
        let mut m = msg("hi", stripe);
        m.extra.ts = 1_700_000_000;
        let look = Look {
            zebra: true,
            stamps: true,
            ..look(true)
        };
        let rows = layout_message(&m, &set, crate::layout::EmoteMode::Text, 40, &look);
        let on = crate::zebra::is_stripe(&rows[0].line.style);
        let first = rows[0].line.spans[0].style.fg;
        (on, first)
    };
    assert_eq!(stamp_of(true), (true, Some(READ_STRIPE)));
    assert_eq!(stamp_of(false), (false, Some(READ)));
    assert_eq!(READ, ratatui::style::Color::Rgb(0x80, 0x80, 0x80));
    assert_eq!(READ_STRIPE, ratatui::style::Color::Rgb(0xbc, 0xbc, 0xbc));
}
