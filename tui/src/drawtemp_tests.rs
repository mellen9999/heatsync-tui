//! a temporary tab is obvious: its label says `temp`, its key leads the footer, and opening it says so once.

use super::*;
use crate::special::tests::app;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn text(term: &Terminal<TestBackend>) -> String {
    term.backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect()
}

#[test]
fn a_temp_tab_wears_the_word_in_the_tab_bar_and_the_saved_ones_do_not() {
    let mut a = app();
    crate::temp::open(&mut a, "forsen");
    let mut term = Terminal::new(TestBackend::new(80, 1)).unwrap();
    term.draw(|f| draw_tabs(f, f.area(), &a)).unwrap();
    let t = text(&term);
    assert_eq!(t.matches("temp").count(), 1, "{t}");
    assert!(t.find("forsen").unwrap() < t.find("temp").unwrap());
}

#[test]
fn keeping_it_takes_the_word_away() {
    let mut a = app();
    crate::temp::open(&mut a, "forsen");
    crate::temp::keep(&mut a);
    let mut term = Terminal::new(TestBackend::new(80, 1)).unwrap();
    term.draw(|f| draw_tabs(f, f.area(), &a)).unwrap();
    assert!(!text(&term).contains("temp"));
    assert_eq!(a.status.as_deref(), Some("kept forsen"));
}

#[test]
fn the_keep_hint_leads_the_footer_on_a_temp_tab_and_is_absent_otherwise() {
    let mut a = app();
    a.mode = InputMode::Normal;
    a.status = None;
    let foot = |a: &App| {
        let mut term = Terminal::new(TestBackend::new(120, 1)).unwrap();
        term.draw(|f| draw_footer(f, f.area(), a, a.channels.len()))
            .unwrap();
        text(&term)
    };
    assert!(!foot(&a).contains("keep"));
    crate::temp::open(&mut a, "forsen");
    a.channels[a.focus].extra = vec![(heatsync_core::Platform::Kick, "forsen".into())];
    a.status = None;
    let t = foot(&a);
    assert!(a.channels[a.focus].merged(), "a merged temp tab");
    let keep = t.find(" s ").or_else(|| t.find("s keep")).expect(&t);
    assert!(keep < t.find("jk").unwrap(), "{t}");
}

#[test]
fn opening_says_it_once_and_focusing_it_again_does_not() {
    let mut a = app();
    crate::temp::open(&mut a, "forsen");
    assert_eq!(a.status.as_deref(), Some("temp tab · s keeps it"));
    a.status = None;
    crate::temp::open(&mut a, "forsen");
    assert_eq!(a.status, None, "already open: just focused");
}

#[test]
fn a_merged_token_opens_one_temp_tab_with_every_feed_and_a_bad_one_opens_nothing() {
    let mut a = app();
    let tabs = a.channels.len();
    crate::temp::open(&mut a, "forsen+kick:forsen2+yt:abcdefghijk");
    assert_eq!(a.channels.len(), tabs + 1);
    let ch = &a.channels[a.focus];
    assert!(ch.temp && ch.merged());
    assert_eq!(ch.subs().count(), 3);
    assert_eq!(a.status.as_deref(), Some("temp tab · s keeps it"));
    // a part that names nothing: refused with a line, nothing opened, the old temp tab kept
    for bad in ["a+kick:", "kick:", "  "] {
        a.status = None;
        crate::temp::open(&mut a, bad);
        assert_eq!(a.channels.len(), tabs + 1, "{bad:?}");
        assert!(
            a.status
                .as_deref()
                .is_some_and(|s| s.starts_with("not a channel")),
            "{bad:?}"
        );
    }
}
