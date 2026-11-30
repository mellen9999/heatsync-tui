use super::*;
use crate::Platform;

fn line(i: &str, parent: &str, root: &str) -> Message {
    let mut m = Message {
        platform: Platform::Twitch,
        user: "u".into(),
        text: format!("t{i}"),
        color: None,
        badges: Vec::new(),
        id: Some(i.to_string()),
        gone: None,
        reply_to: None,
        note: None,
        extra: Default::default(),
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
        uid: None,
    };
    m.extra.parent = parent.to_string();
    m.extra.root = root.to_string();
    m
}

fn buf(v: Vec<Message>) -> VecDeque<Message> {
    v.into()
}

fn ids(b: &VecDeque<Message>, root: &str) -> Vec<String> {
    let set = members(b, root);
    b.iter()
        .filter_map(|m| m.id.clone())
        .filter(|i| set.contains(i))
        .collect()
}

#[test]
fn ids_are_bounded_and_printable() {
    assert_eq!(clean_id("abc-1").as_deref(), Some("abc-1"));
    assert!(clean_id("").is_none());
    assert!(clean_id(&"a".repeat(ID_MAX + 1)).is_none());
    assert!(clean_id(&"a".repeat(ID_MAX)).is_some());
    assert!(clean_id("a\nb").is_none() && clean_id("a\u{7}").is_none());
}

#[test]
fn a_chain_is_the_root_and_everything_answering_it() {
    let b = buf(vec![
        line("a", "", ""),
        line("x", "", ""),
        line("b", "a", "a"),
        line("c", "b", "a"),
        line("y", "x", "x"),
    ]);
    for pick in ["a", "b", "c"] {
        assert_eq!(open(&b, pick), Found::Root("a".into()), "from {pick}");
    }
    assert_eq!(ids(&b, "a"), ["a", "b", "c"]);
}

#[test]
fn a_line_naming_only_its_parent_follows_it_up_to_the_root() {
    let b = buf(vec![
        line("a", "", ""),
        line("b", "a", "a"),
        line("me", "b", ""),
    ]);
    assert_eq!(open(&b, "me"), Found::Root("a".into()));
    assert_eq!(ids(&b, "a"), ["a", "b", "me"]);
}

#[test]
fn a_parent_that_scrolled_away_roots_the_chain_and_a_lone_line_is_alone() {
    let b = buf(vec![line("b", "gone", "gone"), line("c", "b", "gone")]);
    assert_eq!(open(&b, "c"), Found::Root("gone".into()));
    let lone = buf(vec![line("z", "", "")]);
    assert_eq!(open(&lone, "z"), Found::Alone);
    assert_eq!(open(&lone, "nope"), Found::Cant);
    assert_eq!(open(&lone, ""), Found::Cant);
}

#[test]
fn a_cycle_ends_and_a_note_is_never_a_member() {
    let c = buf(vec![line("p", "q", ""), line("q", "p", "")]);
    assert!(matches!(open(&c, "p"), Found::Root(_) | Found::Alone));
    let mut n = line("n", "a", "a");
    n.note = Some(crate::Note {
        kind: crate::NoteKind::Mod,
        what: "x".into(),
    });
    let b = buf(vec![line("a", "", ""), n]);
    assert_eq!(open(&b, "a"), Found::Alone);
}
