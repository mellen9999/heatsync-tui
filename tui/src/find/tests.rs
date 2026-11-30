use super::*;
use heatsync_core::Platform;

fn line(user: &str, text: &str) -> Message {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", user, text, 1);
    m.extra.send = None;
    m
}

#[test]
fn a_plain_term_matches_name_or_words_ignoring_case() {
    let f = Find::compile("  KaPPa ").unwrap();
    assert!(f.test(&line("bob", "so Kappa")));
    assert!(f.test(&line("KappaFan", "hi")));
    assert!(!f.test(&line("bob", "hello")));
}

#[test]
fn at_name_keeps_one_persons_lines_by_prefix() {
    let f = Find::compile("@bo").unwrap();
    assert!(f.test(&line("Bobby", "x")));
    assert!(!f.test(&line("alice", "bob said")));
}

#[test]
fn nothing_to_look_for_is_no_search() {
    assert_eq!(Find::compile("   "), None);
    assert_eq!(Find::compile("@"), None);
    assert_eq!(Find::compile("@ "), None);
}

#[test]
fn a_hit_is_cut_out_and_reversed_and_the_rest_keeps_its_style() {
    let f = Find::compile("pog").unwrap();
    let st = ratatui::style::Style::new().fg(ratatui::style::Color::Green);
    let out = f.light(vec![Span::styled("a POG b pog", st)]);
    let texts: Vec<&str> = out.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(texts, ["a ", "POG", " b ", "pog"]);
    assert!(out[1].style.add_modifier.contains(Modifier::REVERSED));
    assert!(!out[0].style.add_modifier.contains(Modifier::REVERSED));
    assert_eq!(out[0].style.fg, Some(ratatui::style::Color::Green));
}

#[test]
fn a_slashed_pattern_is_plain_text_here() {
    let f = Find::compile("/a.b/").unwrap();
    assert!(f.test(&line("u", "see /a.b/ now")));
    assert!(!f.test(&line("u", "see axb now")));
}
