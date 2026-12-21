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

#[test]
fn a_mod_log_row_is_found_by_action_and_by_who_or_room() {
    use heatsync_core::modlog::{Act, Kind};
    let row = |kind, who: &str, room: &str| {
        crate::modtab::msg(&Act {
            at: 5,
            platform: Platform::Twitch,
            channel: room.into(),
            kind,
            who: who.into(),
            label: "x".into(),
            by: String::new(),
        })
    };
    let ban = row(Kind::Ban, "Troll", "xqc");
    let timeout = row(Kind::Timeout, "alice", "kripp");
    let with = |q: &str, a| {
        let mut s = Search {
            action: a,
            ..Search::default()
        };
        s.set(q);
        s.on
    };
    // an action alone is a search; no action and no word is none
    assert_eq!(with("", None), None);
    let f = with("", Some(Kind::Ban)).unwrap();
    assert!(f.test(&ban) && !f.test(&timeout));
    let f = with("TROLL", None).unwrap();
    assert!(f.test(&ban) && !f.test(&timeout));
    let f = with("kripp", None).unwrap();
    assert!(f.test(&timeout) && !f.test(&ban), "the room counts");
    let f = with("troll", Some(Kind::Timeout)).unwrap();
    assert!(!f.test(&ban) && !f.test(&timeout), "both have to hold");
    let f = with("@tro", Some(Kind::Ban)).unwrap();
    assert!(f.test(&ban) && !f.test(&timeout));
}
