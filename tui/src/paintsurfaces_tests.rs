//! heatsync's own name paint, on every place a name is drawn: a live row, a history row, an @name inside a
//! line, the person card, the line you just sent, and a paint that changes or goes. the spec is the shape the
//! site's `/api/paints` answers with (a gradient `base` and a `fill` of one layer; the glow, effects and
//! underlay a terminal cannot draw are in it too and ignored).

use std::collections::HashMap;

use heatsync_core::Platform;
use ratatui::style::Color;
use serde_json::{json, Value};

use crate::app::{App, InputMode};
use crate::paints::{Paints, UserLook};

const ID: &str = "73";
const COLS: u16 = 80;

fn answer() -> Value {
    json!({
        "paints": {ID: {"v": 1,
            "base": {"type": "linear", "angle": 90, "stops": [
                {"pos": 0, "color": "#ebff64"}, {"pos": 40, "color": "#ffa528"}, {"pos": 80, "color": "#ff4b46"}]},
            "fill": {"hue": null, "angle": 90, "layers": [{"kind": "linear", "stops": [
                {"pos": 0, "color": "#ebff64"}, {"pos": 40, "color": "#ffa528"}, {"pos": 80, "color": "#ff4b46"}]}],
                "breathe": null},
            "glow": null, "effects": [], "underlay": "name"}},
        "plus": {ID: "2026-01-01T00:00:00.000Z"},
        "colors": {ID: "#FF8700"},
        "badges": {}
    })
}

/// the look the tui builds from the site's answer, for one id.
fn look_of(hs: &Value, stv: &Value) -> UserLook {
    let ids = vec![ID.to_string()];
    let got: HashMap<String, UserLook> = crate::paints::resolve(&ids, hs, stv);
    got[ID].clone()
}

fn painted() -> UserLook {
    look_of(
        &answer(),
        &json!({"cosmetics": {ID: {"paint": null, "badge": null}}}),
    )
}

fn said(a: &mut App, who: &str, uid: Option<&str>, text: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", who, text, 1);
    m.extra.send = None;
    m.extra.mine = false;
    m.uid = uid.map(str::to_string);
    a.channels[0].record(m, 1);
}

fn app() -> App {
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Normal;
    crate::layout::pretend_colorterm(true);
    a
}

fn screen(a: &App) -> ratatui::buffer::Buffer {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(COLS, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    t.backend().buffer().clone()
}

/// the foreground of each cell of the first `word` on screen, left to right.
fn colours(a: &App, word: &str) -> Vec<Color> {
    let b = screen(a);
    for y in 0..24 {
        let row: String = (0..COLS).map(|x| b[(x, y)].symbol()).collect();
        if let Some(at) = row.find(word) {
            // cells, not bytes: a row that opens with the reply arrow has a multibyte glyph before the word
            let at = row[..at].chars().count();
            return (at as u16..at as u16 + word.chars().count() as u16)
                .map(|x| b[(x, y)].fg)
                .collect();
        }
    }
    panic!("{word:?} is not on screen");
}

/// the colours the paint itself gives a name this long.
fn wanted(look: &UserLook, name: &str) -> Vec<Color> {
    look.paint
        .as_ref()
        .unwrap()
        .colors(name.chars().count())
        .into_iter()
        .map(|[r, g, b]| Color::Rgb(r, g, b))
        .collect()
}

fn is_painted(c: &[Color]) -> bool {
    c.iter().any(|x| matches!(x, Color::Rgb(..))) && c.windows(2).any(|w| w[0] != w[1])
}

#[test]
fn the_sites_answer_for_a_member_becomes_a_heatsync_paint_a_picked_colour_and_a_plus() {
    let l = painted();
    assert!(l.paint.is_some(), "the gradient is read");
    assert!(!l.stv, "it is heatsync's own, so the 7tv switch leaves it");
    assert_eq!(l.color.as_deref(), Some("#FF8700"));
    assert!(l.plus.is_some());
    // the same id has a 7tv paint too: heatsync's wins
    let both = look_of(
        &answer(),
        &json!({"cosmetics": {ID: {"paint": {"function": "SOLID", "color": 0x00ff00ffu32 as i32}}}}),
    );
    assert_eq!(both.paint, l.paint);
    assert!(!both.stv);
}

#[test]
fn a_live_row_draws_the_name_in_the_paints_colours() {
    let mut a = app();
    said(&mut a, "mellen", Some(ID), "hello there");
    a.paints.insert_for_test(ID, painted());
    let c = colours(&a, "mellen");
    assert_eq!(c, wanted(&painted(), "mellen"));
    assert!(is_painted(&c));
    crate::layout::pretend_colorterm(false);
}

#[test]
fn a_history_row_with_no_sender_id_wears_the_paint_the_tab_learned_for_the_name() {
    let mut a = app();
    // history first, from a source that carries no ids; then the same chatter live, with one
    said(&mut a, "mellen", None, "from the backlog");
    said(&mut a, "mellen", Some(ID), "from the room");
    a.paints.insert_for_test(ID, painted());
    let b = screen(&a);
    let mut seen = 0;
    for y in 0..24 {
        let row: String = (0..COLS).map(|x| b[(x, y)].symbol()).collect();
        if let Some(at) = row.find("mellen") {
            let c: Vec<Color> = (at..at + 6).map(|x| b[(x as u16, y)].fg).collect();
            assert!(is_painted(&c), "row {y}: {row:?}");
            seen += 1;
        }
    }
    assert_eq!(seen, 2, "both rows are on screen");
    crate::layout::pretend_colorterm(false);
}

#[test]
fn an_at_name_inside_a_line_wears_the_chatters_paint() {
    let mut a = app();
    said(&mut a, "mellen", Some(ID), "first");
    said(&mut a, "zed", Some("5"), "go go @mellen now");
    a.paints.insert_for_test(ID, painted());
    let c = colours(&a, "@mellen");
    assert!(is_painted(&c), "{c:?}");
    // one gradient over the whole tag, as a name drawn on its own row has it over the name
    assert_eq!(c, wanted(&painted(), "@mellen"));
    crate::layout::pretend_colorterm(false);
}

#[test]
fn an_at_name_a_tab_never_heard_wears_the_paint_of_the_chatter_another_open_tab_heard() {
    let mut a = app();
    a.channels
        .push(heatsync_core::Channel::new("y_8", Platform::Twitch, 50));
    let other = a.channels.len() - 1;
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "y_8", "mellen", "over here", 1);
    m.extra.send = None;
    m.extra.mine = false;
    m.uid = Some(ID.to_string());
    a.channels[other].record(m, 1);
    said(&mut a, "zed", Some("5"), "go go @mellen now");
    a.paints.insert_for_test(ID, painted());
    let c = colours(&a, "@mellen");
    assert_eq!(c, wanted(&painted(), "@mellen"));
    // a bare name stays this room's alone
    let ch = &a.channels[0];
    assert!(crate::paintoff::heard(&a, ch, Platform::Twitch, "mellen", false).is_none());
    assert!(crate::paintoff::heard(&a, ch, Platform::Twitch, "mellen", true).is_some());
    crate::layout::pretend_colorterm(false);
}

#[test]
fn an_at_name_nobody_has_spoken_as_wears_the_colour_twitch_has_for_them_once_it_is_known() {
    let mut a = app();
    said(&mut a, "zed", Some("5"), "hey @ghost_9 hi");
    let before = colours(&a, "@ghost_9");
    let steady = crate::layout::name_color(Platform::Twitch, "ghost_9", None, None);
    assert!(
        before.iter().all(|c| *c == steady),
        "the steady colour first: {before:?}"
    );
    // twitch's answer lands (the map is what a landed lookup fills): the same tag, redrawn
    a.special
        .follow
        .set_colors(vec![("ghost_9".into(), "#ff00ff".into())]);
    let after = colours(&a, "@ghost_9");
    let want = crate::layout::name_color(Platform::Twitch, "ghost_9", Some("#ff00ff"), None);
    assert!(after.iter().all(|c| *c == want), "{after:?}");
    assert_ne!(want, steady);
    crate::layout::pretend_colorterm(false);
}

fn replied(a: &mut App, to: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "zed", "right", 1);
    m.extra.send = None;
    m.extra.mine = false;
    m.uid = Some("5".into());
    m.reply_to = Some(to.into());
    a.channels[0].record(m, 1);
}

#[test]
fn the_reply_row_is_arrow_name_words_with_the_name_painted_and_no_badge_of_any_kind() {
    let mut a = app();
    said(&mut a, "mellen", Some(ID), "first");
    replied(&mut a, "mellen");
    a.channels[0].messages.back_mut().unwrap().extra.reply_text = "the deck".into();
    // the paint lands after the row was drawn: the next frame wears it
    let plain = colours(&a, "@mellen");
    assert!(!is_painted(&plain), "{plain:?}");
    a.paints.insert_for_test(ID, painted());
    let name = colours(&a, "@mellen");
    assert_eq!(name, wanted(&painted(), "@mellen"));
    // a plus member (the fixture is one) gets no `H` after the name, and no mark anywhere on the row
    assert!(painted().plus_months().is_some());
    let b = screen(&a);
    let row: String = (0..COLS)
        .map(|x| {
            b[(
                x,
                (0..24)
                    .find(|y| {
                        (0..COLS)
                            .map(|x| b[(x, *y)].symbol())
                            .collect::<String>()
                            .contains("↪ @mellen")
                    })
                    .unwrap(),
            )]
                .symbol()
                .to_string()
        })
        .collect();
    assert!(row.contains("↪ @mellen: the deck"), "{row:?}");
    crate::layout::pretend_colorterm(false);
}

#[test]
fn a_line_you_just_sent_wears_your_paint_before_its_echo_lands() {
    let mut a = app();
    // you spoke here before: the tab knows your id
    said(&mut a, "mellen", Some(ID), "earlier");
    a.paints.insert_for_test(ID, painted());
    let mut row = crate::sendmark::stand_in(Platform::Twitch, "x_7", "mellen", "just now", 2);
    row.uid = None;
    a.channels[0].system(row);
    let b = screen(&a);
    let mut painted_rows = 0;
    for y in 0..24 {
        let line: String = (0..COLS).map(|x| b[(x, y)].symbol()).collect();
        if let Some(at) = line.find("mellen") {
            let c: Vec<Color> = (at..at + 6).map(|x| b[(x as u16, y)].fg).collect();
            painted_rows += usize::from(is_painted(&c));
        }
    }
    assert_eq!(painted_rows, 2, "the earlier line and the stand-in");
    crate::layout::pretend_colorterm(false);
}

#[test]
fn a_changed_paint_is_drawn_new_and_a_removed_one_is_a_plain_name() {
    let mut p = Paints::new();
    p.insert_for_test(ID, painted());
    let old = p.cached(ID).unwrap().paint.clone();
    // the site pushes `cosmetic:changed`: the id is asked again, and what comes back replaces it whole
    p.invalidate(&[ID.to_string()]);
    let recolour = json!({"paints": {ID: {"base": {"type": "solid", "stops": [{"color": "#112233", "pos": 0}]}}}});
    let new = look_of(&recolour, &Value::Null);
    p.insert_for_test(ID, new);
    let now = p.cached(ID).unwrap().paint.clone();
    assert_ne!(now, old);
    assert_eq!(now.unwrap().sample(0.0), [0x11, 0x22, 0x33]);
    // removed: the answer holds no paint, and the name draws plain
    let gone = look_of(
        &json!({"paints": {}, "colors": {ID: "#00ff00"}}),
        &Value::Null,
    );
    p.insert_for_test(ID, gone);
    let l = p.cached(ID).unwrap();
    assert!(l.paint.is_none() && l.color.as_deref() == Some("#00ff00"));
}

#[test]
fn a_paint_on_a_terminal_of_256_colours_is_drawn_in_the_nearest_indexes() {
    let mut a = app();
    crate::layout::pretend_colorterm(false);
    said(&mut a, "mellen", Some(ID), "hello there");
    a.paints.insert_for_test(ID, painted());
    let c = colours(&a, "mellen");
    assert!(c.iter().all(|x| matches!(x, Color::Indexed(_))), "{c:?}");
    assert!(
        c.windows(2).any(|w| w[0] != w[1]),
        "a gradient, not one colour: {c:?}"
    );
}

#[test]
fn the_first_line_you_send_in_a_tab_that_never_heard_you_wears_your_paint_too() {
    let mut a = app();
    // another tab has heard you; this one has not
    a.channels
        .push(heatsync_core::Channel::new("y_8", Platform::Twitch, 50));
    a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "y_8", "mellen", "over here", 1);
    m.extra.send = None;
    m.uid = Some(ID.into());
    a.channels[2].record(m, 1);
    said(&mut a, "zed", Some("5"), "someone else talking");
    a.paints.insert_for_test(ID, painted());
    a.me = vec!["mellen".into()];
    a.me_twitch = vec!["mellen".into()];
    a.feed = crate::app::Feed::Live {
        rx: std::sync::mpsc::channel().1,
        start: std::time::Instant::now(),
        connected: true,
    };
    let (tx, _rx) = std::sync::mpsc::channel();
    a.twitch_tx = Some(tx);
    a.focus = 0;
    a.mode = InputMode::Insert;
    a.line.replace_range(0, 0, "hello");
    crate::input::send_focused(&mut a);
    assert!(
        a.channels[0]
            .messages
            .iter()
            .any(|m| m.extra.send.is_some()),
        "the line went out"
    );
    let c = colours(&a, "mellen");
    assert!(is_painted(&c), "{c:?}");
    crate::layout::pretend_colorterm(false);
}
