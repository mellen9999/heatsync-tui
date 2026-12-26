use super::*;
use crate::emote::render::EmoteStore;

const ID: &str = "dQw4w9WgXcQ";

fn key(cols: u16, rows: u16) -> String {
    still_key(&fetch_url(ID).unwrap(), cols, rows)
}

#[test]
fn the_first_link_of_a_line_decides_and_only_a_youtube_video_counts() {
    for t in [
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "look https://youtu.be/dQw4w9WgXcQ?t=5 lol",
        "https://www.youtube.com/shorts/dQw4w9WgXcQ",
        "YouTube.com/live/dQw4w9WgXcQ",
        "www.youtube.com/watch?v=dQw4w9WgXcQ&t=3",
    ] {
        assert_eq!(video_of(t).as_deref(), Some(ID), "{t}");
    }
    for t in [
        "no link here",
        "youtube",
        "https://example.com/page https://youtu.be/dQw4w9WgXcQ",
        "https://www.youtube.com/channel/UCl9i0hDNBdZMxxxxxxxxxx",
        "https://www.youtube.com/watch?v=tooshort",
        "https://youtu.be/dQw4w9WgXcQextra",
        "https://notyoutu.be.evil.example/dQw4w9WgXcQ",
    ] {
        assert_eq!(video_of(t), None, "{t}");
    }
}

#[test]
fn nearly_every_line_is_ruled_out_before_a_link_is_parsed() {
    assert!(!may_link_youtube(
        "hello chat https://example.com/a.png Kappa"
    ));
    assert!(may_link_youtube("see https://YOUTU.be/x"));
    assert!(!may_link_youtube("yout"));
}

#[test]
fn the_picture_is_fetched_through_heatsync_with_the_video_named_whole() {
    let url = fetch_url(ID).unwrap();
    assert!(url.starts_with(&format!("{}/api/img?url=", crate::http::BASE)));
    assert!(
        url.ends_with("https%3A%2F%2Fi.ytimg.com%2Fvi%2FdQw4w9WgXcQ%2Fmqdefault.jpg"),
        "{url}"
    );
    assert_eq!(fetch_url("not an id"), None);
    assert_eq!(fetch_url("dQw4w9WgXcQ/../x"), None);
}

#[test]
fn a_block_is_16_by_9_near_320_by_180_and_never_over_eight_rows() {
    // an ordinary font: eight rows (128 px tall) is the cap, 224 px wide
    assert_eq!(block((8, 16), 100), Some((28, 8)));
    // a small font: 180 px is the ceiling before the row cap
    let (c, r) = block((6, 10), 100).unwrap();
    assert_eq!(r, 8);
    assert!(u32::from(c) * 6 <= 320 && u32::from(r) * 10 <= 180);
    // a big font on a big screen: fewer rows, never past 180 px tall or 320 px wide
    let (c, r) = block((20, 40), 100).unwrap();
    assert!(
        u32::from(r) * 40 <= 180 && u32::from(c) * 20 <= 320,
        "{c}x{r}"
    );
    // the shape stays 16:9 whatever the cell
    for cell in [(8, 16), (7, 14), (9, 19), (10, 20), (12, 24), (6, 12)] {
        let (c, r) = block(cell, 100).unwrap();
        let (w, h) = (f64::from(c * cell.0), f64::from(r * cell.1));
        assert!(
            (w / h - 16.0 / 9.0).abs() < 0.12,
            "{cell:?} {c}x{r}: {}",
            w / h
        );
        assert!((3..=MAX_ROWS).contains(&r));
    }
}

#[test]
fn a_narrow_pane_shrinks_the_picture_and_a_pane_too_narrow_holds_none() {
    for room in 1..=100u16 {
        match block((8, 16), room) {
            Some((c, r)) => assert!(c <= room && (3..=MAX_ROWS).contains(&r), "{room}: {c}x{r}"),
            None => assert!(room < 11, "{room}: three rows fit from 11 columns"),
        }
    }
    assert_eq!(
        block((8, 16), 20),
        Some((18, 5)),
        "shrunk to fit, still 16:9"
    );
    assert_eq!(block((8, 16), 10), None);
    assert_eq!(block((8, 16), 0), None);
    // a zero cell never divides
    assert!(block((0, 0), 50).is_some());
}

fn still_rows(store: &EmoteStore, maxw: u16, text: &str) -> Option<RowPlan> {
    row(text, EmoteMode::Term(store), maxw, 2)
}

#[test]
fn a_ready_picture_is_drawn_two_columns_in_under_the_text() {
    let mut s = EmoteStore::test_store(8, 16);
    s.test_ready(&key(28, 8), 28, &[60]);
    let r = still_rows(&s, 60, "https://youtu.be/dQw4w9WgXcQ").expect("rows");
    assert_eq!(r.h, 8);
    assert_eq!((r.places.len(), r.places[0].col, r.places[0].w), (1, 2, 28));
    assert_eq!(r.places[0].key, key(28, 8));
}

#[test]
fn rows_are_held_before_the_picture_loads_and_asked_for() {
    let s = EmoteStore::test_store(8, 16);
    let r = still_rows(&s, 60, "https://youtu.be/dQw4w9WgXcQ").expect("rows held");
    assert_eq!((r.h, r.places.len()), (8, 0), "the cells wait empty");
    // the same rows once it has landed: nothing moves
    let mut s = s;
    s.test_ready(&key(28, 8), 28, &[60]);
    assert_eq!(
        still_rows(&s, 60, "https://youtu.be/dQw4w9WgXcQ")
            .unwrap()
            .h,
        8
    );
}

#[test]
fn rows_are_taken_only_when_a_picture_can_be_drawn() {
    let mut s = EmoteStore::test_store(8, 16);
    let link = "https://youtu.be/dQw4w9WgXcQ";
    // a text terminal: just the link
    assert!(row(link, EmoteMode::Text, 60, 2).is_none());
    // a pane too narrow for a picture
    assert!(still_rows(&s, 10, link).is_none());
    // a line with no video
    assert!(still_rows(&s, 60, "https://example.com/watch").is_none());
    // a picture that failed
    s.test_fail(&key(28, 8));
    assert!(
        still_rows(&s, 60, link).is_none(),
        "a failed fetch holds no rows"
    );
    // a different pane width is a different block, and it has its own picture
    assert!(still_rows(&s, 24, link).is_some());
}
