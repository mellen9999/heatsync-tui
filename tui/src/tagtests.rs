//! a tagged name in chat text wears that chatter's colour; nothing else about the line moves.

use crate::layout::{layout_message, Look, RowPlan, Tagger};
use heatsync_core::emote::EmoteSet;
use heatsync_core::namebook::NameBook;
use heatsync_core::namecolor::{hashed, readable};
use heatsync_core::{Message, Platform};
use ratatui::style::{Color, Style};

use crate::layout::{name_color, rgb_color};

fn line(p: Platform, user: &str, color: Option<&str>, text: &str) -> Message {
    let mut m = crate::sendmark::stand_in(p, "x_7", user, text, 1);
    m.extra.send = None;
    m.color = color.map(str::to_string);
    m
}

fn book() -> NameBook {
    let mut b = NameBook::default();
    b.note(&line(Platform::Twitch, "Amy_T", Some("#ff0000"), "hi"));
    b.note(&line(Platform::Twitch, "blue", Some("#0000ff"), "hi"));
    b.note(&line(Platform::Twitch, "sleepy___", Some("#00ff00"), "hi"));
    b.note(&line(Platform::Twitch, "ab_c", Some("#ffff00"), "hi"));
    b.note(&line(Platform::Twitch, "a_bc", Some("#00ffff"), "hi"));
    b.note(&line(Platform::Twitch, "what", Some("#ff00ff"), "hi"));
    b.note(&line(Platform::Twitch, "ab", Some("#ff8800"), "hi"));
    b.note(&line(Platform::Kick, "bobby", Some("#00ff00"), "hi"));
    b
}

/// the same closure the pane builds: a heard chatter's colour, a stranger's tag the steady one.
fn tagger(b: &NameBook) -> impl Fn(Platform, &str, bool) -> Option<Color> + '_ {
    move |p, n, at| match b.find(p, n, at) {
        Some(h) => Some(name_color(p, &h.user, h.color.as_deref(), None)),
        None => at.then(|| name_color(p, n, None, None)),
    }
}

fn rows_in(m: &Message, b: &NameBook, on: bool) -> Vec<RowPlan> {
    let tag = tagger(b);
    let tagger: Tagger = &tag;
    let look = Look {
        tagged: on.then_some(tagger),
        ..Look::default()
    };
    layout_message(
        m,
        &EmoteSet::new(),
        crate::layout::EmoteMode::Text,
        40,
        &look,
    )
}

fn rows(text: &str, b: &NameBook, on: bool) -> Vec<RowPlan> {
    rows_in(&line(Platform::Twitch, "zed", None, text), b, on)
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

fn lifted(rgb: u32) -> Option<Color> {
    Some(rgb_color(readable(rgb)))
}

fn hash(name: &str) -> Option<Color> {
    lifted(hashed(name))
}

#[test]
fn a_tagged_chatter_wears_their_colour_any_case_and_punctuation_stays_out() {
    let b = book();
    let r = rows("hey @AMY_t, you ok", &b, true);
    assert_eq!(hue_of(&r, "@AMY_t"), lifted(0xff0000));
    assert_eq!(hue_of(&r, ","), PLAIN, "the comma is plain text");
    let r = rows("(@amy_t?)", &b, true);
    assert_eq!(hue_of(&r, "@amy_t"), lifted(0xff0000));
}

#[test]
fn a_stranger_is_tagged_in_their_steady_colour_and_a_bare_stranger_stays_plain() {
    let b = book();
    let r = rows("hey @nobody and nobody", &b, true);
    assert_eq!(hue_of(&r, "@nobody"), hash("nobody"));
    assert_ne!(hue_of(&r, "@nobody"), PLAIN);
    assert_eq!(hue_of(&r, "nobody"), PLAIN, "no @, never spoke: plain");
}

#[test]
fn the_sites_boundary_decides_what_a_tag_is() {
    let b = book();
    // an @ takes the name wherever it sits: after a letter, after punctuation
    let r = rows("x@amy_t", &b, true);
    assert!(r
        .iter()
        .flat_map(|r| &r.line.spans)
        .any(|s| s.content == "@amy_t" && s.style.fg == lifted(0xff0000)));
    // 25 characters is a name, 26 is not
    let ok = format!("@{}", "a".repeat(25));
    let long = format!("@{}", "a".repeat(26));
    assert_eq!(hue_of(&rows(&ok, &b, true), &ok), hash(&"a".repeat(25)));
    assert_eq!(hue_of(&rows(&long, &b, true), &long), PLAIN);
    // a one-letter name is a tag too
    assert_eq!(hue_of(&rows("@q", &b, true), "@q"), hash("q"));
    // a dot ends the name
    let r = rows("@amy_t.", &b, true);
    assert!(r
        .iter()
        .flat_map(|r| &r.line.spans)
        .any(|s| s.content == "@amy_t" && s.style.fg == lifted(0xff0000)));
}

#[test]
fn a_tag_that_differs_only_by_underscores_means_the_one_chatter_it_fits() {
    let b = book();
    assert_eq!(
        hue_of(&rows("@sleepy", &b, true), "@sleepy"),
        lifted(0x00ff00)
    );
    // two chatters fit @abc: it stays exactly what was typed (a stranger's)
    assert_eq!(hue_of(&rows("@abc", &b, true), "@abc"), hash("abc"));
}

#[test]
fn a_tag_of_a_chatter_from_another_platform_is_a_stranger_here() {
    let b = book();
    let r = rows("@bobby", &b, true);
    assert_eq!(
        hue_of(&r, "@bobby"),
        hash("bobby"),
        "bobby spoke on kick; this line is twitch"
    );
}

#[test]
fn a_bare_name_is_coloured_only_for_someone_who_spoke_three_letters_long_and_not_an_everyday_word()
{
    let b = book();
    let r = rows("amy_t what ab @ab", &b, true);
    assert_eq!(hue_of(&r, "amy_t"), lifted(0xff0000));
    assert_eq!(
        hue_of(&r, "what"),
        PLAIN,
        "an everyday word, even from a chatter of that name"
    );
    assert_eq!(
        hue_of(&rows("@what", &b, true), "@what"),
        lifted(0xff00ff),
        "with an @ it is"
    );
    assert_eq!(hue_of(&r, "ab"), PLAIN, "under 3 is never a bare name");
    assert_eq!(hue_of(&r, "@ab"), lifted(0xff8800), "with an @ it is");
}

#[test]
fn a_dark_colour_is_lifted_to_read_on_the_stripe_and_the_setting_is_the_desktops() {
    let b = book();
    let r = rows("@blue", &b, true);
    let got = hue_of(&r, "@blue");
    assert_eq!(got, lifted(0x0000ff));
    assert_ne!(got, Some(rgb_color(0x0000ff)), "pure blue is lifted");
}

#[test]
fn a_chatter_with_no_colour_wears_the_steady_one_and_picked_beats_native_off_twitch() {
    let m = line(Platform::Twitch, "zed", None, "hello");
    let r = rows_in(&m, &NameBook::default(), false);
    assert_eq!(hue_of(&r, "zed"), hash("zed"));
    let picked = crate::paints::UserLook {
        color: Some("#445566".into()),
        ..Default::default()
    };
    let k = Platform::Kick;
    let t = Platform::Twitch;
    assert_eq!(
        name_color(k, "z", Some("#112233"), Some(&picked)),
        lifted(0x445566).unwrap()
    );
    assert_eq!(
        name_color(t, "z", Some("#112233"), Some(&picked)),
        lifted(0x112233).unwrap()
    );
    assert_eq!(name_color(t, "z", None, Some(&picked)), hash("z").unwrap());
}

#[test]
fn the_reply_line_and_event_text_colour_their_tags_too() {
    let b = book();
    let mut m = line(Platform::Twitch, "zed", None, "ok");
    m.reply_to = Some("amy_t".into());
    m.extra.reply_text = "see @blue".into();
    let r = rows_in(&m, &b, true);
    let first: Vec<_> = r[0].line.spans.iter().collect();
    assert!(
        first
            .iter()
            .any(|s| s.content == "@amy_t" && s.style.fg == lifted(0xff0000)),
        "{first:?}"
    );
    assert!(first
        .iter()
        .any(|s| s.content == "@blue" && s.style.fg == lifted(0x0000ff)));
    let mut ev = line(Platform::Twitch, "zed", None, "thanks @amy_t");
    ev.note = Some(heatsync_core::Note {
        kind: heatsync_core::NoteKind::Sub,
        what: "subscribed".into(),
    });
    let r = rows_in(&ev, &b, true);
    assert_eq!(hue_of(&r, "@amy_t"), lifted(0xff0000));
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

#[test]
fn no_row_of_a_filled_line_starts_on_a_black_cutout() {
    let b = book();
    let tag = |p: Platform, n: &str, at: bool| {
        let h = b.find(p, n, at)?;
        Some(name_color(p, &h.user, h.color.as_deref(), None))
    };
    let tagger: Tagger = &tag;
    let look = Look {
        tagged: Some(tagger),
        ..Look::default()
    };
    let mut m = line(
        Platform::Twitch,
        "zed",
        None,
        "so many words here @Amy_T hi @Amy_T yo @Amy_T",
    );
    m.extra.first = true;
    for w in [12, 16, 24] {
        let rows = layout_message(
            &m,
            &EmoteSet::new(),
            crate::layout::EmoteMode::Text,
            w,
            &look,
        );
        assert!(rows.len() > 1);
        for r in &rows {
            assert_ne!(r.line.spans[0].style.bg, Some(Color::Black));
        }
    }
}

/// the real pane, drawn: the cells of the first row that holds `word`, as (symbol, fg, bold).
fn cells_of(a: &crate::App, w: u16, h: u16, word: &str) -> Vec<(String, Option<Color>, bool)> {
    use ratatui::backend::TestBackend;
    use ratatui::style::Modifier;
    use ratatui::Terminal;
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| {
        let mode = crate::draw::emote_mode(a);
        crate::draw::draw_active(f, f.area(), a, mode)
    })
    .unwrap();
    let b = t.backend().buffer();
    for y in 0..h {
        let row: String = (0..w).map(|x| b[(x, y)].symbol()).collect();
        if let Some(at) = row.find(word) {
            let start = row[..at].chars().count() as u16;
            return (start..start + word.chars().count() as u16)
                .map(|x| {
                    let c = &b[(x, y)];
                    (
                        c.symbol().to_string(),
                        c.style().fg,
                        c.style().add_modifier.contains(Modifier::BOLD),
                    )
                })
                .collect();
        }
    }
    panic!("{word} is not on screen");
}

#[test]
fn a_name_in_your_own_line_is_bold_in_the_colour_of_a_chatter_seen_only_in_loaded_history() {
    let mut a = crate::special::tests::app();
    a.focus = 0;
    // the tab opened after ennortix spoke: their line came as history
    let mut said = line(Platform::Twitch, "ennortix", Some("#ff0000"), "sus");
    said.id = Some("H1".into());
    a.channels[0].backfill("x_7", vec![said]);
    let own = crate::sendmark::stand_in(Platform::Twitch, "x_7", "mellen", "ennortix test", 2);
    a.channels[0].record(own, 2);
    let name = cells_of(&a, 40, 6, "ennortix test");
    let name = &name[..8];
    assert!(name.iter().all(|c| c.2), "bold: {name:?}");
    assert!(
        name.iter()
            .all(|c| c.1.is_some() && c.1 != Some(Color::Rgb(128, 128, 128)) && c.1 != PLAIN),
        "their colour: {name:?}"
    );
}

#[test]
fn a_cheerers_name_is_bold_in_their_colour_in_a_later_line() {
    let mut a = crate::special::tests::app();
    a.focus = 0;
    // bitty only ever cheered, with words: that line is a note, and they spoke in it
    let mut cheer = line(Platform::Twitch, "bitty", Some("#ff0000"), "take my bits");
    cheer.note = Some(heatsync_core::Note {
        kind: heatsync_core::NoteKind::Cheer,
        what: "cheered 100 bits".into(),
    });
    a.channels[0].record(cheer, 1);
    let own = crate::sendmark::stand_in(Platform::Twitch, "x_7", "mellen", "bitty test", 2);
    a.channels[0].record(own, 2);
    let name = cells_of(&a, 40, 6, "bitty test");
    let name = &name[..5];
    assert!(name.iter().all(|c| c.2), "bold: {name:?}");
    assert!(
        name.iter()
            .all(|c| c.1.is_some() && c.1 != Some(Color::Rgb(128, 128, 128)) && c.1 != PLAIN),
        "their colour: {name:?}"
    );
}

// ---- a tagged name wears the paint its chatter has -------------------------------------------------

fn gradient() -> heatsync_core::paint::Paint {
    heatsync_core::paint::Paint::from_heatsync(&serde_json::json!({"base": {"type": "linear",
        "angle": 90, "stops": [{"color": "#ff0000", "pos": 0}, {"color": "#0000ff", "pos": 100}]}}))
    .unwrap()
}

/// the rows of a line saying `text`, with a paint for the one name `painted` and the tagger the pane builds.
fn painted_rows(text: &str, painted: &str, paint: &heatsync_core::paint::Paint) -> Vec<RowPlan> {
    let b = book();
    let tag = tagger(&b);
    let tagger: Tagger = &tag;
    let pt = |_: Platform, n: &str, _: bool, whole: &str| {
        (n == painted).then(|| crate::paintruns::runs(paint, whole, crate::layout::truecolor()))
    };
    let look = Look {
        tagged: Some(tagger),
        tag_paint: Some(&pt),
        ..Look::default()
    };
    layout_message(
        &line(Platform::Twitch, "zed", None, text),
        &EmoteSet::new(),
        crate::layout::EmoteMode::Text,
        40,
        &look,
    )
}

/// each character of the first run of text `word` as drawn, with its colour and whether it is bold.
fn word_inks(rows: &[RowPlan], word: &str) -> Vec<(Option<Color>, bool)> {
    use ratatui::style::Modifier;
    let flat: Vec<(char, Option<Color>, bool)> = rows
        .iter()
        .flat_map(|r| r.line.spans.iter())
        .flat_map(|s| {
            s.content
                .chars()
                .map(|c| (c, s.style.fg, s.style.add_modifier.contains(Modifier::BOLD)))
        })
        .collect();
    let text: String = flat.iter().map(|c| c.0).collect();
    let at = text.find(word).expect("the word is on screen");
    let from = text[..at].chars().count();
    flat[from..from + word.chars().count()]
        .iter()
        .map(|c| (c.1, c.2))
        .collect()
}

#[test]
fn a_tagged_name_with_a_paint_wears_it_across_the_name_in_bold() {
    crate::layout::pretend_colorterm(true);
    let paint = gradient();
    let rows = painted_rows("hey Amy_T and blue", "Amy_T", &paint);
    let amy = word_inks(&rows, "Amy_T");
    assert!(amy.iter().all(|c| c.1), "bold: {amy:?}");
    let reds: Vec<u8> = amy
        .iter()
        .map(|c| match c.0 {
            Some(Color::Rgb(r, _, _)) => r,
            other => panic!("not 24-bit: {other:?}"),
        })
        .collect();
    assert!(
        reds.windows(2).all(|w| w[0] > w[1]),
        "red to blue: {reds:?}"
    );
    // another tagged name, with no paint, keeps its one colour; the words and the wrap do not move
    let blue = word_inks(&rows, "blue");
    assert!(blue.iter().all(|c| c.0 == blue[0].0));
    let plain = rows_in(
        &line(Platform::Twitch, "zed", None, "hey Amy_T and blue"),
        &book(),
        true,
    );
    assert_eq!(flat(&rows), flat(&plain));
    crate::layout::pretend_colorterm(false);
}

/// the red for-you row (any filled row) writes its words white, but a name in them keeps its colour or paint on the
/// black cutout the sender's name sits on; the desktop app and the extension draw it the same way.
#[test]
fn a_name_in_a_filled_line_keeps_its_colour_and_paint_on_the_black_cutout() {
    use ratatui::style::Modifier;
    crate::layout::pretend_colorterm(true);
    let paint = gradient();
    let b = book();
    let tag = tagger(&b);
    let tagger: Tagger = &tag;
    let pt = |_: Platform, n: &str, _: bool, whole: &str| {
        (n == "Amy_T").then(|| crate::paintruns::runs(&paint, whole, crate::layout::truecolor()))
    };
    let look = Look {
        tagged: Some(tagger),
        tag_paint: Some(&pt),
        ..Look::default()
    };
    let mut m = line(Platform::Twitch, "zed", None, "hey Amy_T and blue");
    m.extra.first = true; // a filled row
    let rows = layout_message(
        &m,
        &EmoteSet::new(),
        crate::layout::EmoteMode::Text,
        40,
        &look,
    );
    let cells = |word: &str| -> Vec<(Option<Color>, Option<Color>, bool)> {
        let all: Vec<(char, Style)> = rows
            .iter()
            .flat_map(|r| r.line.spans.iter())
            .flat_map(|s| s.content.chars().map(|c| (c, s.style)))
            .collect();
        let text: String = all.iter().map(|c| c.0).collect();
        let from = text.find(word).expect("the word is on screen");
        let from = text[..from].chars().count();
        all[from..from + word.chars().count()]
            .iter()
            .map(|c| (c.1.fg, c.1.bg, c.1.add_modifier.contains(Modifier::BOLD)))
            .collect()
    };
    let amy = cells("Amy_T");
    assert!(
        amy.iter().all(|c| c.1 == Some(Color::Black) && c.2),
        "cutout, bold: {amy:?}"
    );
    assert_ne!(
        amy[0].0, amy[4].0,
        "the paint runs across the name: {amy:?}"
    );
    let blue = cells("blue");
    assert!(
        blue.iter()
            .all(|c| c.1 == Some(Color::Black) && c.2 && c.0 != PLAIN),
        "colour on the cutout: {blue:?}"
    );
    crate::layout::pretend_colorterm(false);
}

#[test]
fn a_painted_tag_is_indexed_on_256_colours_and_plain_on_the_console() {
    let paint = gradient();
    crate::layout::pretend_colorterm(false);
    let amy = word_inks(&painted_rows("hey Amy_T", "Amy_T", &paint), "Amy_T");
    assert!(
        amy.iter().all(|c| matches!(c.0, Some(Color::Indexed(_)))),
        "{amy:?}"
    );
    assert_ne!(amy[0].0, amy[4].0);
    // the console has too few colours for a gradient: the name keeps the colour it had
    let _tty = crate::tmuxenv::pretend_client("linux", "/dev/tty1");
    let amy = word_inks(&painted_rows("hey Amy_T", "Amy_T", &paint), "Amy_T");
    let want = word_inks(&rows("hey Amy_T", &book(), true), "Amy_T");
    assert_eq!(amy, want);
}

#[test]
fn the_pane_paints_a_tagged_name_unless_that_paint_is_hidden_or_7tvs_with_7tv_off() {
    use crate::paints::UserLook;
    crate::layout::pretend_colorterm(true);
    let mut a = crate::special::tests::app();
    a.focus = 0;
    let mut said = line(Platform::Twitch, "ennortix", Some("#ff0000"), "sus");
    said.uid = Some("77".into());
    a.channels[0].record(said, 1);
    a.paints.insert_for_test(
        "77",
        UserLook {
            paint: Some(gradient()),
            stv: true,
            ..Default::default()
        },
    );
    let own = crate::sendmark::stand_in(Platform::Twitch, "x_7", "mellen", "ennortix test", 2);
    a.channels[0].record(own, 2);
    let colours = |a: &crate::App| {
        let c = cells_of(a, 40, 6, "ennortix test");
        let mut v: Vec<Option<Color>> = c[..8].iter().map(|x| x.1).collect();
        v.dedup();
        v.len()
    };
    assert!(colours(&a) > 3, "painted");
    a.show.seventv = false;
    assert_eq!(colours(&a), 1, "7tv paints off");
    a.show.seventv = true;
    a.hidden_paints.insert("77".into());
    assert_eq!(colours(&a), 1, "hidden here");
    crate::layout::pretend_colorterm(false);
}

#[test]
fn a_reply_context_names_its_parent_in_their_colour_and_paint_on_a_plain_row_and_a_fill() {
    use ratatui::style::Modifier;
    crate::layout::pretend_colorterm(true);
    let paint = gradient();
    let b = book();
    let tag = tagger(&b);
    let tagger: Tagger = &tag;
    let pt = |_: Platform, n: &str, _: bool, whole: &str| {
        (n == "Amy_T").then(|| crate::paintruns::runs(&paint, whole, crate::layout::truecolor()))
    };
    let look = Look {
        tagged: Some(tagger),
        tag_paint: Some(&pt),
        ..Look::default()
    };
    for fill in [false, true] {
        let mut m = line(Platform::Twitch, "zed", None, "yes");
        m.reply_to = Some("Amy_T".into());
        m.extra.reply_text = "hello".into();
        m.extra.first = fill;
        let rows = layout_message(
            &m,
            &EmoteSet::new(),
            crate::layout::EmoteMode::Text,
            40,
            &look,
        );
        let ctx = &rows[0].line.spans;
        let text: String = ctx.iter().map(|s| s.content.as_ref()).collect();
        assert!(text.starts_with("↪ @Amy_T: hello"), "{text:?}");
        let amy: Vec<_> = ctx
            .iter()
            .flat_map(|s| s.content.chars().map(|c| (c, s.style)))
            .filter(|(c, _)| "Amy_T".contains(*c) && *c != ' ')
            .take(5)
            .map(|c| c.1)
            .collect();
        assert_ne!(
            amy[0].fg, amy[4].fg,
            "the paint runs across the name (fill {fill})"
        );
        if fill {
            assert!(
                amy.iter()
                    .all(|s| s.bg == Some(Color::Black) && s.add_modifier.contains(Modifier::BOLD)),
                "{amy:?}"
            );
        }
    }
    crate::layout::pretend_colorterm(false);
}
