//! what a stranger's words draw as, read off the screen buffer of the whole app.

use heatsync_core::proto::{self, Event};
use heatsync_core::sanitize::STACK_MAX;
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use serde_json::json;

/// the cells of the screen after one line from `who` saying `words` landed in a room
fn cells(who: &str, words: &str) -> Vec<String> {
    let mut a = crate::special::tests::app();
    let f = json!({"type": "irc:message", "channel": "xqc", "message": {
        "username": who, "displayName": who, "content": words, "id": "p1"}});
    let Event::Chat(l) = proto::parse(&f.to_string()) else {
        panic!("the line did not land");
    };
    for l in crate::feed::route(&mut a, l, 1) {
        crate::feed::deliver(&mut a, l, 1);
    }
    let mut t = Terminal::new(TestBackend::new(80, 12)).unwrap();
    t.draw(|f| crate::draw::ui(f, &a)).unwrap();
    t.backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol().to_string())
        .collect()
}

#[test]
fn a_pile_of_accents_never_reaches_a_cell() {
    let zalgo = "a".to_string() + &"\u{0300}\u{0301}\u{0302}\u{0303}".repeat(30);
    let screen = cells(&format!("bob{zalgo}"), &format!("hi {zalgo} there"));
    let tallest = screen.iter().map(|s| s.chars().count()).max().unwrap();
    assert!(
        tallest <= 1 + STACK_MAX,
        "a cell holds {tallest} characters"
    );
    assert!(screen.concat().contains("there"));
}

#[test]
fn honest_lines_in_other_scripts_draw_as_sent() {
    for line in [
        "مرحبا بالعالم، كيف حالك؟",
        "שלום עולם, מה שלומך",
        "สวัสดีชาวโลก น้ำ ก๊ก",
        "नमस्ते दुनिया क्षत्रिय",
        "日本語 한국어 🔥 👨\u{200d}👩\u{200d}👧",
        "tiếng việt: ệ ề ễ",
    ] {
        let screen = cells("bob", line).concat();
        let seen: String = screen.chars().filter(|c| !c.is_whitespace()).collect();
        let sent: String = line.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(seen.contains(&sent), "{line:?} drew as {seen:?}");
    }
}
