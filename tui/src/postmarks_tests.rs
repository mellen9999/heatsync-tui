//! a feed post's **bold** and *underlined* words draw in bold and underlined with the marks gone (the site's,
//! the extension's and the desktop app's rule, heatsync_core::markup); a chat line keeps its stars as typed.

use crate::layout::{layout_message, EmoteMode, Look};
use heatsync_core::emote::EmoteSet;
use heatsync_core::{Message, Platform, Tag, TagKind};
use ratatui::style::Modifier;

fn line(text: &str, post: bool) -> Message {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "amy", text, 1);
    m.extra.send = None;
    if post {
        m.tags = vec![Tag::new("[OP]", TagKind::Op)];
    }
    m
}

/// the row's words, and each piece of them with whether it is bold / underlined.
fn drawn(m: &Message) -> (String, Vec<(String, bool, bool)>) {
    let rows = layout_message(m, &EmoteSet::new(), EmoteMode::Text, 80, &Look::default());
    let spans = &rows[0].line.spans;
    let all = spans.iter().map(|s| s.content.as_ref()).collect();
    let pieces = spans
        .iter()
        .map(|s| {
            (
                s.content.trim().to_string(),
                s.style.add_modifier.contains(Modifier::BOLD),
                s.style.add_modifier.contains(Modifier::UNDERLINED),
            )
        })
        .collect();
    (all, pieces)
}

fn has(p: &[(String, bool, bool)], word: &str, bold: bool, under: bool) -> bool {
    p.iter().any(|x| x.0 == word && x.1 == bold && x.2 == under)
}

#[test]
fn a_posts_marks_draw_bold_and_underlined_and_are_gone() {
    let (row, p) = drawn(&line("a **loud** and *low* word, 2*3*4", true));
    assert!(!row.contains('*'), "{row}");
    assert!(row.contains("a loud and low word, 234"), "{row}");
    assert!(has(&p, "loud", true, false), "{p:?}");
    assert!(has(&p, "low", false, true), "{p:?}");
    // a mark inside a word: the word stays one word, only its middle underlined
    assert!(has(&p, "3", false, true), "{p:?}");
    assert!(has(&p, "and", false, false), "{p:?}");
}

#[test]
fn a_chat_line_and_names_and_links_keep_their_marks() {
    let (row, _) = drawn(&line("a **loud** one", false));
    assert!(
        row.contains("a **loud** one"),
        "a chat line is drawn as typed: {row}"
    );
    let (row, p) = drawn(&line(
        "hi @some_user_name see https://x.com/a_b_c **go**",
        true,
    ));
    assert!(
        row.contains("@some_user_name") && row.contains("https://x.com/a_b_c"),
        "{row}"
    );
    assert!(has(&p, "go", true, false), "{p:?}");
}
