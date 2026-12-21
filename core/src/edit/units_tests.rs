//! an emote in the draft the box draws as a picture is one position: motions step over it whole, edits take
//! it whole (its overlays with it, and the one space that parted it), the cursor never rests inside it.

#![allow(clippy::single_range_in_vec_init)]

use super::*;

fn key(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
}

fn special(k: KeyCode) -> KeyEvent {
    KeyEvent::new(k, KeyModifiers::NONE)
}

/// drive keys; `<esc>` and `<bs>` and `<del>` are spelled out.
fn run(l: &mut Line, keys: &str) {
    let mut it = keys.chars();
    while let Some(c) = it.next() {
        if c == '<' {
            let tag: String = it.by_ref().take_while(|&c| c != '>').collect();
            l.key(special(match tag.as_str() {
                "esc" => KeyCode::Esc,
                "bs" => KeyCode::Backspace,
                "del" => KeyCode::Delete,
                "left" => KeyCode::Left,
                "right" => KeyCode::Right,
                other => panic!("unknown key <{other}>"),
            }));
        } else {
            l.key(key(c));
        }
    }
}

/// the draft typed, with these char ranges as pictures; insert mode, the caret at the end.
fn typed(text: &str, units: &[Range<usize>]) -> Line {
    let mut l = Line::default();
    run(&mut l, text);
    l.set_units(units.to_vec());
    l
}

/// the same, in normal mode with the cursor on the first char.
fn normal(text: &str, units: &[Range<usize>]) -> Line {
    let mut l = typed(text, units);
    run(&mut l, "<esc>0");
    l
}

// "hi Kappa x": the emote stands on 3..8
const KAPPA: Range<usize> = 3..8;
// "a Kappa notL b": the emote and its overlay are one stack on 2..12
const STACK: Range<usize> = 2..12;

#[test]
fn hh_lands_on_an_emote() {
    let mut l = typed("hi Kappa x", &[KAPPA]);
    run(&mut l, "<esc>");
    assert_eq!(l.cursor(), 9);
    run(&mut l, "h");
    assert_eq!(l.cursor(), 8, "the space");
    run(&mut l, "h");
    assert_eq!(l.cursor(), 3, "the emote, from its first letter");
    // never inside its letters, however it is reached
    run(&mut l, "h");
    assert_eq!(l.cursor(), 2);
    run(&mut l, "$");
    assert_eq!(l.cursor(), 9);
    run(&mut l, "2h");
    assert_eq!(l.cursor(), 3);
}

#[test]
fn l_over_a_stack_is_one_step() {
    let mut l = normal("a Kappa notL b", &[STACK]);
    run(&mut l, "l");
    assert_eq!(l.cursor(), 1, "the space before it");
    run(&mut l, "l");
    assert_eq!(l.cursor(), 2, "on the stack");
    run(&mut l, "l");
    assert_eq!(l.cursor(), 12, "past the whole of it: one step, not eleven");
    let mut l = normal("a Kappa notL b", &[STACK]);
    run(&mut l, "2l");
    assert_eq!(l.cursor(), 2);
    run(&mut l, "<right>");
    assert_eq!(l.cursor(), 12);
    run(&mut l, "<left>");
    assert_eq!(l.cursor(), 2);
    run(&mut l, "<left>");
    assert_eq!(l.cursor(), 1);
}

#[test]
fn a_stack_at_the_end_holds_the_cursor_on_its_first_letter() {
    let mut l = normal("a Kappa notL", &[STACK]);
    run(&mut l, "$");
    assert_eq!(l.cursor(), 2);
    run(&mut l, "l");
    assert_eq!(l.cursor(), 2);
    // esc from typing right after it lands on it
    let mut l = typed("a Kappa notL", &[STACK]);
    run(&mut l, "<esc>");
    assert_eq!(l.cursor(), 2);
}

#[test]
fn x_removes_the_emote_with_its_overlay_stack_and_only_that() {
    let mut l = normal("a Kappa notL b", &[STACK]);
    run(&mut l, "ll");
    assert_eq!(l.cursor(), 2);
    run(&mut l, "x");
    // the stack goes whole, its space stays
    assert_eq!(l.text(), "a  b");
    assert_eq!(l.cursor(), 2);
    // and the register holds what left, for p
    run(&mut l, "P");
    assert_eq!(l.text(), "a Kappa notL b");
    // u puts it back
    let mut l = normal("a Kappa notL b", &[STACK]);
    run(&mut l, "llxu");
    assert_eq!(l.text(), "a Kappa notL b");
}

#[test]
fn a_second_x_takes_the_space_like_plain_vi() {
    let mut l = normal("hi Kappa x", &[KAPPA]);
    run(&mut l, "wx");
    assert_eq!(l.text(), "hi  x");
    run(&mut l, "x");
    assert_eq!(l.text(), "hi x");
    // at the start
    let mut l = normal("Kappa x", &[0..5]);
    run(&mut l, "x");
    assert_eq!(l.text(), " x");
    run(&mut l, "x");
    assert_eq!(l.text(), "x");
    // at the end
    let mut l = normal("hi Kappa", &[3..8]);
    run(&mut l, "$x");
    assert_eq!(l.text(), "hi ");
    // alone
    let mut l = normal("Kappa", &[0..5]);
    run(&mut l, "x");
    assert_eq!(l.text(), "");
    // X from the space after it takes the emote, not its last letter
    let mut l = normal("hi Kappa x", &[KAPPA]);
    run(&mut l, "$hX");
    assert_eq!(l.text(), "hi  x");
    // two emotes side by side: one x, one emote
    let mut l = normal("Kappa Pog x", &[0..5, 6..9]);
    run(&mut l, "x");
    assert_eq!(l.text(), " Pog x");
}

#[test]
fn backspace_in_insert_removes_the_unit_and_only_the_unit() {
    // right after it, in the middle
    let mut l = typed("a Kappa notL b", &[STACK]);
    l.cursor = 12;
    run(&mut l, "<bs>");
    assert_eq!(l.text(), "a  b");
    assert_eq!(l.cursor(), 2);
    // at the end
    let mut l = typed("a Kappa notL", &[STACK]);
    run(&mut l, "<bs>");
    assert_eq!(l.text(), "a ");
    assert_eq!(l.cursor(), 2);
    // the space after it first, as typing it was: then the emote
    let mut l = typed("Kappa ", &[0..5]);
    run(&mut l, "<bs>");
    assert_eq!(l.text(), "Kappa");
    // (the face reads the pictures again before every key)
    l.set_units([0..5]);
    run(&mut l, "<bs>");
    assert_eq!(l.text(), "");
    // one undo step
    let mut l = typed("a Kappa notL b", &[STACK]);
    l.cursor = 12;
    run(&mut l, "<bs><esc>u");
    assert_eq!(l.text(), "a Kappa notL b");
    // delete, right before it, is the same
    let mut l = typed("a Kappa notL b", &[STACK]);
    l.cursor = 2;
    run(&mut l, "<del>");
    assert_eq!(l.text(), "a  b");
}

#[test]
fn insert_arrows_cross_an_emote_whole() {
    let mut l = typed("a Kappa notL b", &[STACK]);
    l.cursor = 12;
    run(&mut l, "<left>");
    assert_eq!(l.cursor(), 2);
    run(&mut l, "<right>");
    assert_eq!(l.cursor(), 12);
}

#[test]
fn i_and_a_go_before_and_after_the_whole_unit() {
    let mut l = normal("a Kappa notL b", &[STACK]);
    run(&mut l, "llaZ");
    assert_eq!(l.text(), "a Kappa notLZ b");
    let mut l = normal("a Kappa notL b", &[STACK]);
    run(&mut l, "lliZ");
    assert_eq!(l.text(), "a ZKappa notL b");
}

#[test]
fn word_motions_treat_the_stack_as_one_word() {
    let mut l = normal("a Kappa notL b", &[STACK]);
    run(&mut l, "w");
    assert_eq!(l.cursor(), 2);
    run(&mut l, "w");
    assert_eq!(l.cursor(), 13, "past the stack, not to its second word");
    run(&mut l, "b");
    assert_eq!(l.cursor(), 2);
    run(&mut l, "b");
    assert_eq!(l.cursor(), 0);
    let mut l = normal("a Kappa notL b", &[STACK]);
    run(&mut l, "e");
    assert_eq!(
        l.cursor(),
        2,
        "its end is the stack's end: the unit is one position"
    );
    run(&mut l, "e");
    assert_eq!(l.cursor(), 13);
}

#[test]
fn dw_s_and_x_with_counts_take_it_whole() {
    let mut l = normal("a Kappa notL b", &[STACK]);
    run(&mut l, "wdw");
    assert_eq!(l.text(), "a b");
    let mut l = normal("a Kappa notL b", &[STACK]);
    run(&mut l, "wsZ<esc>");
    assert_eq!(l.text(), "a Z b");
    let mut l = normal("a Kappa notL b", &[STACK]);
    run(&mut l, "wyl$p");
    assert_eq!(l.text(), "a Kappa notL bKappa notL");
    // an operator that reaches into it takes it whole: dh from the space after
    let mut l = normal("hi Kappa x", &[KAPPA]);
    run(&mut l, "$hdh");
    assert_eq!(l.text(), "hi  x");
}

#[test]
fn r_and_tilde_leave_an_emotes_letters_alone() {
    let mut l = normal("hi Kappa x", &[KAPPA]);
    run(&mut l, "lllrZ");
    assert_eq!(l.text(), "hi Z x");
    let mut l = normal("hi Kappa x", &[KAPPA]);
    run(&mut l, "4~");
    assert_eq!(l.text(), "HI Kappa x");
}

#[test]
fn units_that_no_longer_stand_on_the_text_are_ignored() {
    let mut l = normal("hi Kappa x", &[KAPPA]);
    // the text changed under the ranges (a completion, a paste): plain letters until they are read again
    l.replace_range(0, 0, "yo ");
    run(&mut l, "0lll");
    assert_eq!(l.cursor(), 3);
    run(&mut l, "x");
    assert_eq!(l.text(), "yo i Kappa x");
}

#[test]
fn with_no_units_every_key_is_plain_vi() {
    let mut l = normal("hi Kappa x", &[]);
    run(&mut l, "lll");
    assert_eq!(l.cursor(), 3);
    run(&mut l, "x");
    assert_eq!(l.text(), "hi appa x");
}

#[test]
fn bad_ranges_are_dropped_not_trusted() {
    let mut l = typed("hi Kappa x", &[3..3, 5..30, 3..8, 4..6]);
    l.set_units(vec![3..8, 4..6, 20..22, 9..9]);
    assert_eq!(l.units, vec![3..8]);
}
