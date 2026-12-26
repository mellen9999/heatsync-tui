//! a copy from the other channel of a shared chat says where it is from: the tag leads the
//! first row, before the name, and a line of the room's own wears none.

use crate::layout::{layout_message, EmoteMode, Look};
use heatsync_core::emote::EmoteSet;
use heatsync_core::{sharedroom, Message, Platform};

fn first_row(m: &Message) -> String {
    let rows = layout_message(m, &EmoteSet::new(), EmoteMode::Text, 60, &Look::default());
    rows[0]
        .line
        .spans
        .iter()
        .map(|s| s.content.as_ref())
        .collect()
}

fn line(shared: &str) -> Message {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "guest", "hello there", 1);
    m.extra.send = None;
    m.extra.sent = None;
    m.extra.shared = shared.to_string();
    m
}

#[test]
fn a_shared_copy_says_where_it_is_from_before_the_name() {
    let id = "900000000000000020";
    sharedroom::named(id, "otherchan");
    let row = first_row(&line(id));
    assert!(row.starts_with("[shared:otherchan] "), "{row}");
    assert!(
        row.find("guest").unwrap() > row.find("otherchan").unwrap(),
        "{row}"
    );
}

#[test]
fn until_the_room_has_a_name_the_tag_says_only_shared() {
    let row = first_row(&line("900000000000000021"));
    assert!(row.starts_with("[shared] "), "{row}");
}

#[test]
fn a_line_of_the_rooms_own_wears_no_tag() {
    assert!(!first_row(&line("")).contains("[shared"));
}
