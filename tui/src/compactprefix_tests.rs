//! the front of a row, cell by cell: the stamp, the platform mark, the badges, the name, then its colon.
//! one cell between groups, none between the badges, and no cell kept empty for a picture that is not
//! coming. every row kind (chat, /me, whisper, mention, sub, went live, switched to) is asserted exactly,
//! on the text tier and on a picture tier whose frame gave the line no picture (tmux past its cap).
//! `_` stands for a blank cell and `#` for a cell a picture covers, so a gap can be counted by eye.

use crate::badgepics::{BadgePics, BadgeView, Map};
use crate::emote::render::{badge_key, EmoteStore};
use crate::layout::{layout_message, EmoteMode, Look, Names, RowPlan};
use crate::paints::UserLook;
use heatsync_core::emote::EmoteSet;
use heatsync_core::{Badge, Channel, Message, Note, NoteKind, Platform, Tag, TagKind};
use serde_json::json;

const SUB12: &str = "https://static-cdn.jtvnw.net/badges/v1/sub12/2";
const MOD: &str = "https://static-cdn.jtvnw.net/badges/v1/mod/2";
const FLAIR: &str = "https://static-cdn.jtvnw.net/badges/v1/flair/2";
const TS: u64 = 1_700_000_000;

fn plain(text: &str) -> Message {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "room", "bob", text, TS);
    m.extra.send = None;
    m.extra.sent = None;
    m.extra.mine = false;
    m
}

fn badged(text: &str) -> Message {
    let mut m = plain(text);
    m.badges = vec![
        Badge::from_name("moderator", 1).unwrap(),
        Badge::from_name("subscriber", 12).unwrap(),
    ];
    m
}

fn noted(kind: NoteKind, what: &str, text: &str) -> Message {
    let mut m = plain(text);
    m.note = Some(Note {
        kind,
        what: what.into(),
    });
    m
}

/// the stamp as the row draws it (the time and one cell)
fn stamp() -> String {
    let (h, mi) = crate::clock::hhmm(TS);
    format!("{} ", crate::clock::label(h, mi, false))
}

/// the room a continuation row hangs under: the stamp and `[T] `
fn hang() -> String {
    " ".repeat(stamp().len() + 4)
}

fn member() -> UserLook {
    UserLook {
        plus: Some(i64::try_from(crate::clock::now_secs()).unwrap() - 2_700_000),
        ..Default::default()
    }
}

/// every cell of every row as text: a blank is `_`, a cell a picture covers is `#`
fn cells(rows: &[RowPlan]) -> Vec<String> {
    rows.iter()
        .map(|r| {
            let mut s: Vec<char> = r
                .line
                .spans
                .iter()
                .flat_map(|s| s.content.chars())
                .collect();
            for p in &r.places {
                for c in p.col..p.col + p.w {
                    if let Some(x) = s.get_mut(usize::from(c)) {
                        *x = '#';
                    }
                }
            }
            s.iter().map(|c| if *c == ' ' { '_' } else { *c }).collect()
        })
        .collect()
}

/// the text tier: stamps and a merged tab's platform mark on
fn text_look() -> Look<'static> {
    Look {
        stamps: true,
        tag_platform: true,
        ..Look::default()
    }
}

/// a member's row (the plus mark stands among the badges before the name)
fn member_rows(m: &Message, w: u16) -> Vec<String> {
    let user = member();
    let look = Look {
        user: Some(&user),
        ..text_look()
    };
    cells(&layout_message(
        m,
        &EmoteSet::new(),
        EmoteMode::Text,
        w,
        &look,
    ))
}

/// anyone else's row
fn rows(m: &Message, w: u16) -> Vec<String> {
    let look = text_look();
    cells(&layout_message(
        m,
        &EmoteSet::new(),
        EmoteMode::Text,
        w,
        &look,
    ))
}

/// what a row reads as, written with real spaces
fn under(s: &str) -> String {
    s.replace(' ', "_")
}

#[test]
fn a_chat_row_is_one_cell_between_groups_and_none_between_badges() {
    // stamp, one cell, the platform mark, one cell, the badges and the plus mark flush, one cell, the name
    assert_eq!(
        member_rows(&badged("hello"), 60),
        [under(&format!("{}[T] MSH bob: hello", stamp()))]
    );
    // no badges: the name follows the mark after one cell, never two
    assert_eq!(
        rows(&plain("hello"), 60),
        [under(&format!("{}[T] bob: hello", stamp()))]
    );
}

#[test]
fn a_wrapped_chat_row_hangs_under_the_words_after_the_stamp_and_the_mark() {
    assert_eq!(
        rows(&plain("one two three four five six seven"), 32),
        [
            under(&format!("{}[T] bob: one two three", stamp())),
            under(&format!("{}four five six seven", hang())),
        ]
    );
}

#[test]
fn an_action_row_has_the_same_front() {
    let mut m = badged("waves");
    m.extra.action = true;
    let got = member_rows(&m, 60);
    assert!(
        got[0].starts_with(&under(&format!("{}[T] MSH bob", stamp()))),
        "{got:?}"
    );
}

#[test]
fn a_whisper_says_which_way_it_went_one_cell_each_side_of_the_arrow() {
    let mut m = plain("psst");
    m.tags = vec![Tag {
        text: String::new(),
        kind: TagKind::Whisper,
    }];
    assert_eq!(
        rows(&m, 60),
        [under(&format!("{}[T] bob ► you: psst", stamp()))]
    );
    m.extra.whisper_to = "amy".into();
    assert_eq!(
        rows(&m, 60),
        [under(&format!("{}[T] bob ► amy: psst", stamp()))]
    );
}

#[test]
fn a_line_that_pings_you_wears_one_fill_cell_before_the_name_and_none_after_a_stamp() {
    let me = ["me".to_string()];
    let m = plain("hi @me");
    // no stamp: the name's black cutout never sits in the first column, so one cell of fill leads
    let look = Look {
        me: Names::all(&me),
        ..Look::default()
    };
    assert_eq!(
        cells(&layout_message(
            &m,
            &EmoteSet::new(),
            EmoteMode::Text,
            40,
            &look
        )),
        ["_bob:_hi_@me"]
    );
    // a stamp leads instead: nothing is added after it
    let look = Look {
        stamps: true,
        ..look
    };
    assert_eq!(
        cells(&layout_message(
            &m,
            &EmoteSet::new(),
            EmoteMode::Text,
            40,
            &look
        )),
        [under(&format!("{}bob: hi @me", stamp()))]
    );
}

#[test]
fn a_sub_row_is_its_mark_then_the_name_then_the_words_one_cell_apart() {
    let m = noted(NoteKind::Sub, "subscribed for 3 months", "thanks");
    assert_eq!(
        rows(&m, 40),
        [
            under(&format!("{}[T] ★ bob subscribed for 3 months", stamp())),
            under(&format!("{}· thanks", hang())),
        ]
    );
}

#[test]
fn a_went_live_row_and_a_switched_row_are_the_name_then_the_mark_one_cell_apart() {
    let live = noted(NoteKind::Live, "went live", "the title");
    assert_eq!(
        rows(&live, 60),
        [under(&format!(
            "{}[T] bob ● went live · the title",
            stamp()
        ))]
    );
    let cat = noted(NoteKind::Category, "switched to Doom", "");
    assert_eq!(
        rows(&cat, 60),
        [under(&format!("{}[T] bob ● switched to Doom", stamp()))]
    );
}

/// a tab whose room's badge map has landed
struct Tier {
    pics: BadgePics,
    ch: Channel,
}

fn tier() -> Tier {
    let mut pics = BadgePics::new(true);
    pics.seed(
        Platform::Twitch,
        "room",
        Map::twitch(&json!({"badges": {"subscriber/12": SUB12, "moderator/1": MOD}})),
    );
    pics.extra.seed_flair(5, Some(FLAIR));
    Tier {
        pics,
        ch: Channel::new("room", Platform::Twitch, 10),
    }
}

/// a store of 8x16 cells (a badge slot is two cells) holding these pictures
fn store(ready: &[&str]) -> EmoteStore {
    let mut s = EmoteStore::test_store(8, 16);
    for u in ready {
        s.test_ready(&badge_key(u), 2, &[100]);
    }
    s
}

fn picture_rows(t: &Tier, s: &EmoteStore, m: &Message, held: bool) -> Vec<String> {
    let user = member();
    let look = Look {
        user: Some(&user),
        badges: Some(BadgeView {
            pics: &t.pics,
            ch: &t.ch,
            held,
        }),
        ..text_look()
    };
    cells(&layout_message(
        m,
        &EmoteSet::new(),
        EmoteMode::Term(s),
        60,
        &look,
    ))
}

#[test]
fn a_line_the_frame_gave_no_picture_stands_its_letters_with_no_blank_after_them() {
    let t = tier();
    let want = under(&format!("{}[T] MSH bob: hello", stamp()));
    // the budget gave it nothing: the same cells as the text tier, its pictures built or not
    for s in [store(&[MOD, SUB12]), store(&[])] {
        assert_eq!(
            picture_rows(&t, &s, &badged("hello"), true),
            std::slice::from_ref(&want)
        );
        // and a flair of the chatter, which has no letter to show, takes no cell either
        let mut flair = badged("hello");
        flair.uid = Some("5".into());
        assert_eq!(
            picture_rows(&t, &s, &flair, true),
            std::slice::from_ref(&want)
        );
    }
}

#[test]
fn a_picture_on_its_way_keeps_its_slot_so_the_line_does_not_move_when_it_lands() {
    let t = tier();
    let m = badged("hello");
    let waiting = picture_rows(&t, &store(&[]), &m, false);
    let landed = picture_rows(&t, &store(&[MOD, SUB12]), &m, false);
    let at = |rows: &[String]| rows[0].find("bob").expect("the name");
    assert_eq!(at(&waiting), at(&landed), "{waiting:?} {landed:?}");
    // the platform's logo is the leftmost badge, two cells for twitch (its picture not here yet: the letter holds
    // them), then two cells a badge, the pictures flush against each other, then the name (the plus mark, its own
    // picture not here, holds its slot as a letter and a blank)
    assert_eq!(landed, [under(&format!("{}T ####H  bob: hello", stamp()))]);
    assert_eq!(waiting, [under(&format!("{}T M S H  bob: hello", stamp()))]);
}

#[test]
fn a_row_on_a_screen_has_the_same_cells() {
    use crate::special::tests::app;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    let mut a = app();
    a.focus = 0;
    a.stamps = true;
    a.channels[0].messages.clear();
    let mut m = plain("hello");
    m.badges = badged("").badges;
    a.channels[0].record(m, 1);
    let mut t = Terminal::new(TestBackend::new(40, 3)).unwrap();
    t.draw(|f| {
        let mode = crate::draw::emote_mode(&a);
        crate::draw::draw_active(f, f.area(), &a, mode)
    })
    .unwrap();
    let b = t.backend().buffer();
    let screen: Vec<String> = (0..3)
        .map(|y| (0..40).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect();
    let line = screen
        .iter()
        .find(|r| r.contains("hello"))
        .expect("the line is on screen");
    assert_eq!(
        line.trim_end(),
        format!("{}MS bob: hello", stamp()),
        "{screen:?}"
    );
}
