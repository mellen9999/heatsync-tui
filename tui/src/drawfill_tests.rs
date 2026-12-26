//! the pane is never left half empty while lines exist under the cursor, and the read line sits by
//! the line's own place in the tab, whatever is hidden around it.

use super::*;
use crate::special::tests::app;
use heatsync_core::filter::HIDDEN;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

/// an app whose first tab holds exactly `n` one-row lines, `line0` the oldest.
fn fed(n: usize) -> App {
    let mut a = app();
    a.focus = 0;
    a.channels[0].messages.clear();
    for i in 0..n {
        let mut m =
            crate::sendmark::stand_in(Platform::Twitch, "x_7", "u", &format!("line{i}."), 1);
        m.extra.send = None;
        m.extra.sent = None;
        a.channels[0].record(m, 1);
    }
    assert_eq!(a.channels[0].messages.len(), n);
    a
}

/// the chat body drawn at 30 x `h`.
fn body(a: &App, h: u16) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(30, h)).unwrap();
    t.draw(|f| {
        let mode = emote_mode(a);
        draw_active(f, f.area(), a, mode)
    })
    .unwrap();
    let b = t.backend().buffer();
    (0..h)
        .map(|y| (0..30).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

fn abs(a: &App, i: usize) -> u64 {
    let c = &a.channels[0];
    heatsync_core::scroll::abs_of(c.seq, c.messages.len(), i)
}

#[test]
fn the_cursor_on_the_oldest_line_shows_the_lines_under_it_not_an_empty_pane() {
    let mut a = fed(20);
    a.mode = InputMode::Cursor;
    a.cursor = abs(&a, 0);
    let rows = body(&a, 6);
    assert!(rows[0].contains("line0."), "{rows:?}");
    assert!(rows[5].contains("line5."), "{rows:?}");
    assert!(rows.iter().all(|r| !r.trim().is_empty()), "{rows:?}");
}

#[test]
fn the_cursor_in_the_middle_still_sits_on_the_bottom_row() {
    let mut a = fed(20);
    a.mode = InputMode::Cursor;
    a.cursor = abs(&a, 12);
    let rows = body(&a, 6);
    assert!(rows[5].contains("line12."), "{rows:?}");
    assert!(rows[0].contains("line7."), "{rows:?}");
}

#[test]
fn the_read_line_is_under_the_last_line_read_when_a_newer_line_is_hidden() {
    let mut a = fed(10);
    a.channels[0].read = Some(abs(&a, 5));
    a.channels[0].messages[7].extra.look |= HIDDEN;
    let rows = body(&a, 12);
    let at = rows
        .iter()
        .position(|r| r.starts_with("───"))
        .expect("a rule");
    assert!(rows[at - 1].contains("line5."), "{rows:?}");
    assert!(rows[at + 1].contains("line6."), "{rows:?}");
}

#[test]
fn the_read_line_shows_when_the_last_line_read_is_itself_hidden() {
    let mut a = fed(10);
    a.channels[0].read = Some(abs(&a, 5));
    a.channels[0].messages[5].extra.look |= HIDDEN;
    let rows = body(&a, 12);
    let at = rows
        .iter()
        .position(|r| r.starts_with("───"))
        .expect("a rule");
    assert!(rows[at - 1].contains("line4."), "{rows:?}");
    assert!(rows[at + 1].contains("line6."), "{rows:?}");
}

#[test]
fn no_read_line_when_every_newer_line_is_hidden() {
    let mut a = fed(10);
    a.channels[0].read = Some(abs(&a, 8));
    a.channels[0].messages[9].extra.look |= HIDDEN;
    assert!(!body(&a, 12).iter().any(|r| r.starts_with("───")));
}

#[test]
fn the_read_line_shows_under_the_cursor_when_the_pane_fills_downward() {
    let mut a = fed(20);
    a.mode = InputMode::Cursor;
    a.cursor = abs(&a, 0);
    a.channels[0].read = Some(abs(&a, 2));
    let rows = body(&a, 8);
    let at = rows
        .iter()
        .position(|r| r.starts_with("───"))
        .expect("a rule");
    assert!(rows[at - 1].contains("line2."), "{rows:?}");
    assert!(rows[at + 1].contains("line3."), "{rows:?}");
    assert!(rows[7].contains("line6."), "{rows:?}");
}

#[test]
fn streamer_mode_holds_back_whisper_words_and_keeps_who_sent_them() {
    let mut a = fed(0);
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "amy", "the secret words", 1);
    m.extra.send = None;
    m.extra.sent = None;
    m.tags.push(heatsync_core::Tag::new(
        "whisper",
        heatsync_core::TagKind::Whisper,
    ));
    a.channels[0].record(m, 1);
    let mut plain = crate::sendmark::stand_in(Platform::Twitch, "x_7", "bob", "open chat words", 2);
    plain.extra.send = None;
    plain.extra.sent = None;
    a.channels[0].record(plain, 2);
    let shown = |a: &App| body(a, 4).join("\n");
    let before = shown(&a);
    // the row reads `whisper amy ► you: the secret words`: the pane is narrow, so the words wrap
    assert!(before.contains("the secret"), "{before}");
    a.alerts.streamer = true;
    let after = shown(&a);
    assert!(!after.contains("secret"), "{after}");
    assert!(after.contains("amy"), "who stays: {after}");
    // the pane is 30 wide, so the held words may wrap: look for the first of them
    let first = tr("special.streamer_held")
        .split(' ')
        .next()
        .unwrap_or_default();
    assert!(after.contains(first), "{after}");
    assert!(
        after.contains("open chat words"),
        "public chat is untouched: {after}"
    );
}
