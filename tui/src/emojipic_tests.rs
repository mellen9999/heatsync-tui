//! an emoji of a chat line on the picture tier is a picture as tall as an emote, an overlay emote lays on
//! the emoji (or the emote) before it as one picture and its word is never left on the line, and a
//! terminal with no pictures keeps the text. the line is the one that went wrong: "deliver us to the
//! promised land Praying 🏜️ RainTime fog0".

use crate::emote::render::{EmoteStore, BIG_H, EMOTE_H};
use crate::layout::{layout_message, EmoteMode, Look, RowPlan};
use heatsync_core::emoji::layer_url;
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::{Message, Platform};
use unicode_width::UnicodeWidthStr;

const DESERT: &str = "\u{1F3DC}\u{FE0F}";
const LINE: &str = "deliver us to the promised land Praying \u{1F3DC}\u{FE0F} RainTime fog0";

fn em(name: &str, zw: bool) -> Emote {
    Emote {
        name: name.into(),
        url: format!("https://cdn.test/7tv/{name}.webp"),
        provider: "7tv".into(),
        id: name.into(),
        animated: false,
        zero_width: zw,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    }
}

fn set() -> EmoteSet {
    EmoteSet::from_list([em("Praying", false), em("RainTime", true), em("fog", true)])
}

fn msg(text: &str) -> Message {
    Message {
        platform: Platform::Twitch,
        user: "u".into(),
        text: text.into(),
        color: None,
        badges: Vec::new(),
        id: None,
        gone: None,
        reply_to: None,
        note: None,
        extra: Default::default(),
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
        uid: None,
    }
}

fn rows(text: &str, set: &EmoteSet, mode: EmoteMode, w: u16, look: &Look) -> Vec<RowPlan> {
    layout_message(&msg(text), set, mode, w, look)
}

fn flat(rows: &[RowPlan]) -> String {
    rows.iter()
        .map(|r| {
            r.line
                .spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// every picture of the rows: column, width and key (a stack's layers one per line, `|` here).
fn pics(rows: &[RowPlan]) -> Vec<(u16, u16, String)> {
    rows.iter()
        .flat_map(|r| r.places.iter())
        .map(|p| (p.col, p.w, p.key.replace('\n', "|")))
        .collect()
}

/// a store (an 8x16 cell grid) with every picture of the line built.
fn ready(text: &str, set: &EmoteSet, emoji: &[&str]) -> EmoteStore {
    let mut store = EmoteStore::test_store(8, 16);
    crate::layout::each_stack(text, set, EmoteSet::none(), false, |k| {
        store.test_ready_sixel(k, &[60])
    });
    for e in emoji {
        store.test_ready_sixel(&layer_url(e), &[60]);
    }
    store.begin_frame();
    store
}

#[test]
fn an_overlay_after_an_emoji_is_one_picture_with_the_emoji_under_it_and_no_word_is_left() {
    let set = set();
    let store = ready(LINE, &set, &[]);
    let r = rows(LINE, &set, EmoteMode::Term(&store), 80, &Look::default());
    let text = flat(&r);
    assert!(
        !text.contains("RainTime") && !text.contains("fog"),
        "{text:?}"
    );
    assert!(
        !text.contains('\u{1F3DC}'),
        "the emoji is the picture: {text:?}"
    );
    let want = format!(
        "{}|https://cdn.test/7tv/RainTime.webp|https://cdn.test/7tv/fog.webp",
        layer_url(DESERT)
    );
    let got = pics(&r);
    // Praying, then the emoji with both overlays on it: two pictures, none besides
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0].2, "https://cdn.test/7tv/Praying.webp");
    assert_eq!(got[1].2, want);
    assert_eq!(r[0].h, EMOTE_H, "a row with a picture is an emote tall");
}

#[test]
fn an_overlay_after_an_emote_is_one_picture_and_no_word_is_left() {
    let set = set();
    let text = "hi Praying RainTime fog0 end";
    let store = ready(text, &set, &[]);
    let r = rows(text, &set, EmoteMode::Term(&store), 80, &Look::default());
    let shown = flat(&r);
    assert!(
        !shown.contains("RainTime") && !shown.contains("fog"),
        "{shown:?}"
    );
    assert_eq!(
        pics(&r).iter().map(|p| p.2.as_str()).collect::<Vec<_>>(),
        ["https://cdn.test/7tv/Praying.webp|https://cdn.test/7tv/RainTime.webp|https://cdn.test/7tv/fog.webp"]
    );
    assert!(shown.contains("end"));
}

#[test]
fn an_emoji_in_a_line_is_a_picture_as_wide_and_tall_as_an_emote() {
    let set = set();
    let text = "go Praying \u{1F306} now";
    let store = ready(text, &set, &["\u{1F306}"]);
    let r = rows(text, &set, EmoteMode::Term(&store), 80, &Look::default());
    let got = pics(&r);
    assert_eq!(got.len(), 2, "{got:?}");
    let (emote, emoji) = (&got[0], &got[1]);
    assert_eq!(emoji.2, layer_url("\u{1F306}"));
    assert_eq!(emoji.1, emote.1, "as wide as an emote's square");
    assert_eq!(r[0].h, EMOTE_H, "as tall as an emote");
    assert!(
        !flat(&r).contains('\u{1F306}'),
        "no small glyph beside the picture"
    );
    // the cells of the picture are blank and the words stay in order
    assert!(flat(&r).starts_with("u: go"));
    assert!(flat(&r).trim_end().ends_with("now"));
}

#[test]
fn an_emoji_loading_holds_its_footprint_and_swaps_in_place() {
    let text = "a \u{1F306} b";
    let loading = EmoteStore::test_store(8, 16);
    let r = rows(
        text,
        EmoteSet::none(),
        EmoteMode::Term(&loading),
        80,
        &Look::default(),
    );
    assert!(pics(&r).is_empty());
    assert!(flat(&r).contains('\u{1F306}'), "the glyph holds the cells");
    assert!(
        loading.test_wanted(&layer_url("\u{1F306}")),
        "and the picture is asked for"
    );
    let loaded = ready(text, EmoteSet::none(), &["\u{1F306}"]);
    let r2 = rows(
        text,
        EmoteSet::none(),
        EmoteMode::Term(&loaded),
        80,
        &Look::default(),
    );
    let p = pics(&r2);
    assert_eq!(p.len(), 1);
    // the word after it starts in the same column either way
    let after = |rows: &[RowPlan]| {
        let t = flat(rows);
        t.find(" b").map(|i| UnicodeWidthStr::width(&t[..i]))
    };
    assert_eq!(after(&r), after(&r2));
    assert_eq!(p[0].0, 5, "after `u: a `");
}

#[test]
fn an_emoji_glued_to_words_keeps_the_word_whole() {
    let text = "lol\u{1F306}\u{1F306}!";
    let store = ready(text, EmoteSet::none(), &["\u{1F306}"]);
    let r = rows(
        text,
        EmoteSet::none(),
        EmoteMode::Term(&store),
        80,
        &Look::default(),
    );
    let p = pics(&r);
    assert_eq!(p.len(), 2);
    assert_eq!(
        p[1].0,
        p[0].0 + p[0].1,
        "side by side, nothing between them"
    );
    assert!(flat(&r).starts_with("u: lol"));
    assert!(flat(&r).trim_end().ends_with('!'));
}

#[test]
fn a_line_of_only_emoji_is_big_like_a_line_of_only_emotes() {
    let text = "\u{1F306} \u{1F306}";
    let mut store = EmoteStore::test_store(8, 16);
    let key = crate::emote::render::big_key(&layer_url("\u{1F306}"));
    store.test_ready_sixel(&key, &[60]);
    store.begin_frame();
    let look = Look {
        big_rows: 40,
        ..Look::default()
    };
    let r = rows(text, EmoteSet::none(), EmoteMode::Term(&store), 80, &look);
    assert_eq!(pics(&r).len(), 2, "{:?}", flat(&r));
    assert_eq!(r[0].h, BIG_H);
}

#[test]
fn emoji_size_1x_keeps_the_text_and_a_failed_picture_is_the_text() {
    let text = "a \u{1F306} b";
    let store = ready(text, EmoteSet::none(), &["\u{1F306}"]);
    let small = Look {
        emoji_small: true,
        ..Look::default()
    };
    let r = rows(text, EmoteSet::none(), EmoteMode::Term(&store), 80, &small);
    assert!(pics(&r).is_empty() && flat(&r).contains('\u{1F306}'));
    assert_eq!(r[0].h, 1);

    let mut failed = EmoteStore::test_store(8, 16);
    failed.test_fail(&layer_url("\u{1F306}"));
    let r = rows(
        text,
        EmoteSet::none(),
        EmoteMode::Term(&failed),
        80,
        &Look::default(),
    );
    assert!(pics(&r).is_empty());
    assert_eq!(flat(&r).trim_end(), "u: a \u{1F306} b");
    assert_eq!(r[0].h, 1);
}

#[test]
fn with_no_pictures_the_emoji_stays_text_and_the_overlay_words_follow_it() {
    let set = set();
    let r = rows(LINE, &set, EmoteMode::Text, 80, &Look::default());
    let text = flat(&r);
    assert!(
        text.ends_with("Praying \u{1F3DC}\u{FE0F} RainTime fog0"),
        "the line reads as it was said: {text:?}"
    );
    assert!(pics(&r).is_empty());
    assert_eq!(r[0].h, 1);
    // the same on an emote: the base, then the overlay words
    let r = rows(
        "hi Praying RainTime fog0",
        &set,
        EmoteMode::Text,
        80,
        &Look::default(),
    );
    assert_eq!(flat(&r), "u: hi Praying RainTime fog0");
}

/// the real path: the system's emoji font, the real loaders and builders. no font on the machine = nothing
/// to prove here (the tests above hold the layout).
#[cfg(target_os = "linux")]
#[test]
fn the_real_loaders_build_the_emoji_and_the_picture_lands_in_the_square_an_emote_has() {
    if crate::emote::emojifind::find().is_none() {
        eprintln!("SKIPPED: no colour emoji font on this machine");
        return;
    }
    let text = "hi \u{1F3DC}\u{FE0F} there";
    let mut store = EmoteStore::test_live(8, 16);
    let look = Look::default();
    let t0 = std::time::Instant::now();
    let r = loop {
        let r = rows(text, EmoteSet::none(), EmoteMode::Term(&store), 80, &look);
        if !pics(&r).is_empty() {
            break r;
        }
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(60),
            "the emoji never came: {:?}",
            flat(&r)
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        store.pump();
        store.begin_frame();
    };
    let p = pics(&r);
    assert_eq!(
        p[0].1,
        store.square_cells(),
        "the footprint an emote's square has"
    );
    assert_eq!(r[0].h, EMOTE_H);
}
