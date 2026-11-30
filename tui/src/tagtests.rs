//! a tagged name in chat text wears that chatter's colour; nothing else about the line moves.

use crate::layout::{layout_message, Look, RowPlan, Tagger};
use heatsync_core::emote::EmoteSet;
use heatsync_core::namebook::NameBook;
use heatsync_core::{Message, Platform};
use ratatui::style::Color;

fn line(p: Platform, user: &str, color: Option<&str>, text: &str) -> Message {
    let mut m = crate::sendmark::stand_in(p, "xqc", user, text, 1);
    m.extra.send = None;
    m.color = color.map(str::to_string);
    m
}

fn book() -> NameBook {
    let mut b = NameBook::default();
    b.note(&line(Platform::Twitch, "Amy_T", Some("#ff0000"), "hi"));
    b.note(&line(Platform::Kick, "bobby", Some("#00ff00"), "hi"));
    b
}

fn rows(text: &str, b: &NameBook, on: bool) -> Vec<RowPlan> {
    let tag = |p: Platform, n: &str, at: bool| {
        let h = b.find(p, n, at)?;
        Some(crate::layout::name_color(h.color.as_deref(), None))
    };
    let tagger: Tagger = &tag;
    let look = Look {
        tagged: on.then_some(tagger),
        ..Look::default()
    };
    let m = line(Platform::Twitch, "zed", None, text);
    layout_message(
        &m,
        &EmoteSet::new(),
        crate::layout::EmoteMode::Text,
        24,
        &look,
    )
}

const PLAIN: Option<Color> = Some(Color::White);

fn hue_of(rows: &[RowPlan], word: &str) -> Option<Color> {
    rows.iter()
        .flat_map(|r| r.line.spans.iter())
        .find(|s| s.content.trim() == word)
        .and_then(|s| s.style.fg)
}

fn flat(rows: &[RowPlan]) -> Vec<String> {
    rows.iter()
        .map(|r| r.line.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect()
}

#[test]
fn a_tagged_chatter_wears_their_colour_any_case_and_punctuation_stays_out() {
    let b = book();
    let r = rows("hey @AMY_t, you ok", &b, true);
    assert_eq!(hue_of(&r, "@AMY_t"), Some(Color::Rgb(255, 0, 0)));
    assert_eq!(hue_of(&r, ","), PLAIN, "the comma is plain text");
    let r = rows("(@amy_t?)", &b, true);
    assert_eq!(hue_of(&r, "@amy_t"), Some(Color::Rgb(255, 0, 0)));
}

#[test]
fn an_unheard_name_stays_plain() {
    let b = book();
    let r = rows("hey @nobody and @amy_t", &b, true);
    assert_eq!(hue_of(&r, "@nobody"), PLAIN);
    assert_ne!(hue_of(&r, "@amy_t"), PLAIN);
}

#[test]
fn a_chatter_of_another_platform_is_not_this_lines_name() {
    let b = book();
    let r = rows("@bobby", &b, true);
    assert_eq!(
        hue_of(&r, "@bobby"),
        PLAIN,
        "bobby spoke on kick; this line is twitch"
    );
}

#[test]
fn a_bare_name_is_coloured_only_for_someone_who_spoke_and_not_an_everyday_word() {
    let mut b = book();
    b.note(&line(Platform::Twitch, "what", Some("#ffff00"), "x"));
    let r = rows("amy_t what @what", &b, true);
    assert_eq!(hue_of(&r, "amy_t"), Some(Color::Rgb(255, 0, 0)));
    assert_eq!(hue_of(&r, "what"), PLAIN, "an everyday word");
    assert_eq!(
        hue_of(&r, "@what"),
        Some(Color::Rgb(255, 255, 0)),
        "with @ it is a tag"
    );
}

#[test]
fn the_words_wrap_exactly_as_they_did() {
    let b = book();
    for text in [
        "@amy_t is here and @amy_t, again @amy_t! and a very long tail of words",
        "x @bobby @amy_t(@amy_t) averyveryveryverylongwordthatneverfits @amy_t",
    ] {
        assert_eq!(
            flat(&rows(text, &b, true)),
            flat(&rows(text, &b, false)),
            "{text}"
        );
    }
}

#[test]
fn the_book_holds_a_bounded_number_of_names() {
    let mut b = NameBook::default();
    for i in 0..5000 {
        b.note(&line(Platform::Twitch, &format!("user{i}"), None, "x"));
    }
    assert!(b.len() <= 2000, "{}", b.len());
}

#[test]
fn events_and_this_apps_own_rows_teach_no_name() {
    let mut b = NameBook::default();
    let mut m = line(Platform::Twitch, "pending", None, "x");
    m.extra.send = Some(heatsync_core::SendMark::Pending);
    b.note(&m);
    let mut m = line(Platform::Twitch, "noted", None, "x");
    m.extra.local = true;
    b.note(&m);
    assert!(b.is_empty());
}
