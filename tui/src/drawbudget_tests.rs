//! inside tmux one cap counts every picture a frame shows: the draft being typed takes its
//! pictures first (the box, then the `:` list), the chat what is left.

use super::*;
use crate::emote::render::EmoteStore;
use crate::picbudget::TMUX;
use heatsync_core::emote::Emote;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn kappa() -> Emote {
    Emote {
        name: "Kappa".into(),
        url: "u/Kappa".into(),
        provider: "7tv".into(),
        id: "Kappa".into(),
        animated: false,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    }
}

fn typing(text: &str) -> App {
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Insert;
    a.focus = 0;
    a.emotes[0] = EmoteSet::from_list([kappa()]).into();
    a.line.replace_range(0, 0, text);
    a
}

fn tmux_store() -> EmoteStore {
    let mut s = EmoteStore::test_store(8, 16).test_in_tmux();
    s.test_ready_sixel("u/Kappa", &[60]);
    s.test_ready_sixel(&crate::emote::render::badge_key("u/Kappa"), &[60]);
    s.begin_frame();
    s
}

fn kappas(n: usize) -> String {
    vec!["Kappa"; n].join(" ")
}

#[test]
fn the_box_takes_its_pictures_first_and_the_chat_gets_the_rest() {
    let store = tmux_store();
    let mode = EmoteMode::Term(&store);
    let mut b = budget(mode);
    let pics = crate::boxpics::pictures(&typing(&kappas(3)), mode, &mut b);
    assert_eq!(pics.len(), 3, "three fit");
    assert!(b.take(TMUX - 3), "the chat has the rest");
    assert!(!b.open(), "and no more");
}

#[test]
fn a_box_too_full_for_the_cap_shows_words_and_takes_nothing() {
    let store = tmux_store();
    let mode = EmoteMode::Term(&store);
    let mut b = budget(mode);
    assert!(crate::boxpics::pictures(&typing(&kappas(TMUX + 1)), mode, &mut b).is_empty());
    assert!(b.take(TMUX), "the chat keeps the whole cap");
}

#[test]
fn outside_tmux_nothing_is_counted() {
    let mut store = EmoteStore::test_store(8, 16).test_flattening();
    store.test_ready_sixel("u/Kappa", &[60]);
    store.begin_frame();
    let mode = EmoteMode::Term(&store);
    let pics = crate::boxpics::pictures(&typing(&kappas(TMUX + 1)), mode, &mut budget(mode));
    assert_eq!(pics.len(), TMUX + 1);
}

/// the `:` list drawn with what is left: its rows' pictures when they all fit, else none.
fn pick(left: usize) -> (bool, usize) {
    let store = tmux_store();
    let mode = EmoteMode::Term(&store);
    let set = EmoteSet::from_list([kappa()]);
    let p = crate::tablist::Pick::open_colon(":ka", 3, 0, Default::default(), |_, _| {
        heatsync_core::complete::Ranked {
            first: vec!["Kappa".into()],
            rest: Vec::new(),
            glyphs: Vec::new(),
            alts: Vec::new(),
        }
    })
    .unwrap();
    let mut b = budget(mode);
    assert!(b.take(TMUX - left));
    let mut t = Terminal::new(TestBackend::new(30, 1)).unwrap();
    t.draw(|f| {
        draw_pick(
            f,
            f.area(),
            &p,
            &set,
            mode,
            &mut b,
            &Said {
                mark: &|_| None,
                source: &|_| None,
            },
        )
    })
    .unwrap();
    let pictured = t.backend().buffer()[(1, 0)].symbol() == "\u{a0}";
    let mut rest = 0;
    while b.claim(1) {
        rest += 1;
    }
    (pictured, rest)
}

#[test]
fn the_list_shows_its_pictures_only_when_the_cap_has_room() {
    assert_eq!(pick(4), (true, 3), "one row, one picture taken");
    assert_eq!(pick(0), (false, 0), "no room: the names alone");
}

/// the tab list (not the `:` list) wears its pictures too: someone cycling emotes sees how each looks.
#[test]
fn the_tab_list_wears_its_pictures_like_the_colon_list() {
    let store = tmux_store();
    let mode = EmoteMode::Term(&store);
    let set = EmoteSet::from_list([kappa()]);
    let p = crate::tablist::Pick::open("Ka", 2, 0, |_, _| heatsync_core::complete::Ranked {
        first: vec!["Kappa".into()],
        rest: Vec::new(),
        glyphs: Vec::new(),
        alts: Vec::new(),
    })
    .unwrap();
    assert!(!p.is_colon());
    let mut t = Terminal::new(TestBackend::new(30, 1)).unwrap();
    t.draw(|f| {
        draw_pick(
            f,
            f.area(),
            &p,
            &set,
            mode,
            &mut budget(mode),
            &Said {
                mark: &|_| None,
                source: &|_| None,
            },
        )
    })
    .unwrap();
    assert_eq!(
        t.backend().buffer()[(1, 0)].symbol(),
        "\u{a0}",
        "a picture's cells"
    );
}

/// each emote row of the tab list says where it comes from, dim at its right end, when it has room.
#[test]
fn a_tab_list_row_carries_its_source_when_it_has_room() {
    let p = crate::tablist::Pick::open("Ka", 2, 0, |_, _| heatsync_core::complete::Ranked {
        first: vec!["Kappa".into()],
        rest: Vec::new(),
        glyphs: Vec::new(),
        alts: Vec::new(),
    })
    .unwrap();
    let row = |w: u16| -> String {
        let said = |_: usize| Some("twitch global".to_string());
        p.lines_with(w, 0, &|_| None, &said)[0]
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect()
    };
    assert_eq!(row(30), " Kappa           twitch global");
    assert_eq!(row(14), " Kappa", "no room: the name alone");
}

const MOD_ART: &str = "https://static-cdn.jtvnw.net/badges/v1/mod/2";

/// the first tab holds `n` lines from a moderator saying `text` (a mod badge, a picture ready for it
/// in the store the caller makes), the room's badge map already in.
fn mods_say(n: usize, text: &str) -> App {
    let mut a = crate::special::tests::app();
    a.focus = 0;
    a.emotes[0] = EmoteSet::from_list([kappa()]).into();
    a.badges = crate::badgepics::BadgePics::new(true);
    a.badges.seed(
        Platform::Twitch,
        "x_7",
        crate::badgepics::Map::twitch(&serde_json::json!({"badges": {"moderator/1": MOD_ART}})),
    );
    a.channels[0].messages.clear();
    for i in 0..n {
        let mut m =
            crate::sendmark::stand_in(Platform::Twitch, "x_7", "u", &format!("{text} {i}"), 1);
        m.extra.send = None;
        m.extra.sent = None;
        m.badges = vec![heatsync_core::Badge::from_name("moderator", 1).unwrap()];
        a.channels[0].record(m, 1);
    }
    a
}

fn tmux_store_with_badge() -> EmoteStore {
    let mut s = EmoteStore::test_store(8, 16).test_in_tmux();
    s.test_ready_sixel("u/Kappa", &[60]);
    s.test_ready_sixel(&crate::emote::render::badge_key(MOD_ART), &[60]);
    s.begin_frame();
    s
}

/// the chat body drawn at 40 x `h`, one string per row.
fn chat(a: &App, mode: EmoteMode, h: u16) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(40, h)).unwrap();
    t.draw(|f| draw_active(f, f.area(), a, mode)).unwrap();
    let b = t.backend().buffer();
    (0..h)
        .map(|y| (0..40).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

/// a badge is a picture inside tmux's own sixel, as it is on every other graphics tier: its slot holds
/// the picture's cells, not the letter.
#[test]
fn a_badge_is_a_picture_inside_tmux_that_keeps_the_sixel_itself() {
    let store = tmux_store_with_badge();
    let rows = chat(&mods_say(1, "hello"), EmoteMode::Term(&store), 3);
    let line = rows.iter().find(|r| r.contains("hello")).expect("the line");
    assert!(line.contains('\u{a0}'), "the picture's cells: {rows:?}");
    assert!(!line.contains('M'), "not the letter: {rows:?}");
}

const FLAIR: &str = "https://static-cdn.jtvnw.net/badges/v1/flair/2";

/// the key a run of these badge pictures is asked for and drawn by, on a black cell.
fn run(urls: &[&str]) -> String {
    crate::emote::render::run_key(urls).expect("a run of two or more")
}

/// `n` moderator badges on every line of the first tab, every line a chatter with a sub flair (id 5).
fn mods_with_flair(n: usize, lines: usize) -> App {
    let mut a = mods_say(lines, "hello");
    a.badges.extra.seed_flair(5, Some(FLAIR));
    for m in a.channels[0].messages.iter_mut() {
        m.uid = Some("5".into());
        m.badges = vec![heatsync_core::Badge::from_name("moderator", 1).unwrap(); n];
    }
    a
}

/// a store inside tmux with only these run pictures built (never the badges alone).
fn tmux_store_with_runs(runs: &[&[&str]]) -> EmoteStore {
    let mut s = EmoteStore::test_store(8, 16).test_in_tmux();
    s.test_ready_sixel("u/Kappa", &[60]);
    for r in runs {
        s.test_ready_sixel(&run(r), &[60]);
    }
    s.begin_frame();
    s
}

/// the cap is tmux's: the newest lines take the pictures, a line's badges (one picture, however many) before its
/// emotes. a line whose emotes and badges do not all fit keeps its emotes and shows the badges as letters;
/// past that, words.
#[test]
fn the_newest_lines_keep_badges_then_emotes_then_words_inside_tmux() {
    let store = tmux_store_with_runs(&[&[MOD_ART, MOD_ART]]);
    // each line wears two badges (one picture). the cap is 16. lines 6, 5, 4: three emotes and the badges =
    // 4 pictures each (12); line 3: one emote and the badges = 2 (14); line 2 would take 3 and has 2 left: its
    // two emotes alone; lines 1 and 0: nothing left
    let mut a = mods_say(7, "Kappa");
    for (i, m) in a.channels[0].messages.iter_mut().enumerate() {
        m.badges = vec![heatsync_core::Badge::from_name("moderator", 1).unwrap(); 2];
        m.text = match i {
            4..=6 => format!("Kappa Kappa Kappa {i}"),
            2 => format!("Kappa Kappa {i}"),
            _ => format!("Kappa {i}"),
        };
    }
    let rows = chat(&a, EmoteMode::Term(&store), 20);
    let text = |i: usize| {
        rows.iter()
            .find(|r| r.trim_end().ends_with(&format!(" {i}")))
            .unwrap_or_else(|| panic!("line {i}: {rows:?}"))
            .clone()
    };
    for i in 3..7 {
        assert!(
            !text(i).contains('M') && text(i).contains('\u{a0}'),
            "{:?}",
            text(i)
        );
    }
    assert!(
        text(2).contains("MM") && text(2).contains('\u{a0}'),
        "{:?}",
        text(2)
    );
    for i in 0..2 {
        assert!(
            text(i).contains("Kappa") && !text(i).contains('\u{a0}') && text(i).contains("MM"),
            "{:?}",
            text(i)
        );
    }
}

/// the cap is tmux's and emotes come first: twelve lines of a badge and an emote each cost 24 as they were, 16
/// to spend, so only the newest eight had their pictures and four lines said their emote as a word. now the
/// badge pictures go to the newest four lines only, the older eight keep their badge letters and every line
/// keeps its emote's picture.
#[test]
fn twelve_lines_of_a_badge_and_an_emote_each_all_keep_their_emote_inside_tmux() {
    let store = tmux_store_with_badge();
    let a = mods_say(12, "Kappa");
    let rows = chat(&a, EmoteMode::Term(&store), 30);
    let line = |i: usize| {
        rows.iter()
            .find(|r| r.trim_end().ends_with(&format!(" {i}")))
            .unwrap_or_else(|| panic!("line {i}: {rows:?}"))
            .clone()
    };
    // the emote is its picture's cells ("\u{a0}") or its word
    let pictured = (0..12).filter(|&i| !line(i).contains("Kappa")).count();
    println!("lines with their emote's picture: {pictured} of 12");
    assert_eq!(pictured, 12, "every line keeps its emote picture: {rows:?}");
    // the badge: a picture on the newest four lines (no letter), the letter on the older eight
    for i in 0..12 {
        let l = line(i);
        assert_eq!(l.contains('M'), i < 8, "line {i}: {l:?}");
    }
}

/// a merged tab's lines wear the platform's mark, and inside tmux the logo and the line's badges are ONE picture:
/// the logo costs the frame nothing more than the badges did, so every line keeps its emote picture as before.
/// the logo is a picture on the newest four lines (the ones whose badges are pictures when pictures run short) and
/// `[T]` on the older ones, whose badges are letters too.
#[test]
fn inside_tmux_the_platform_logo_and_the_badges_are_one_picture() {
    use crate::emote::{logo, render::mark_key};
    let both = [logo::url(Platform::Twitch), MOD_ART];
    let store = tmux_store_with_runs(&[&both]);
    let mut a = mods_say(12, "Kappa");
    a.channels[0].extra = vec![(Platform::Kick, "x_7".into())];
    let rows = chat(&a, EmoteMode::Term(&store), 30);
    let line = |i: usize| {
        rows.iter()
            .find(|r| r.trim_end().ends_with(&format!(" {i}")))
            .unwrap_or_else(|| panic!("line {i}: {rows:?}"))
            .clone()
    };
    for i in 0..12 {
        let l = line(i);
        assert_eq!(
            l.contains("[T]"),
            i < 8,
            "line {i}: the logo on the newest four: {l:?}"
        );
        assert!(
            !l.contains("Kappa"),
            "every line keeps its emote picture: {l:?}"
        );
        if i >= 8 {
            assert!(
                l.starts_with("\u{a0}\u{a0}\u{a0}\u{a0}"),
                "logo and badge, 2 + 2 cells: {l:?}"
            );
        }
    }
    // the run is the only mark picture asked for: the logo alone was never wanted
    assert!(!store.test_asked(&mark_key(logo::url(Platform::Twitch))));
    // a lone line has pictures to spare, the same
    let mut a = mods_say(1, "hello");
    a.channels[0].extra = vec![(Platform::Kick, "x_7".into())];
    let rows = chat(&a, EmoteMode::Term(&store), 3);
    assert!(!rows.iter().any(|r| r.contains("[T]")), "{rows:?}");
}

/// a line with no badge picture to join keeps the logo as a picture of its own, counted like any other.
#[test]
fn inside_tmux_a_line_with_no_badge_wears_the_logo_alone() {
    use crate::emote::{logo, render::mark_key};
    let mut store = EmoteStore::test_store(8, 16).test_in_tmux();
    store.test_ready_sixel(&mark_key(logo::url(Platform::Twitch)), &[60]);
    store.begin_frame();
    let mut a = mods_say(1, "hello");
    a.channels[0].extra = vec![(Platform::Kick, "x_7".into())];
    a.channels[0]
        .messages
        .iter_mut()
        .for_each(|m| m.badges.clear());
    let rows = chat(&a, EmoteMode::Term(&store), 3);
    let l = rows.iter().find(|r| r.contains("hello")).expect("the line");
    assert!(l.starts_with("\u{a0}\u{a0}"), "{l:?}");
    assert!(!l.contains("[T]"), "{l:?}");
}

/// one picture per run, not one per badge: twelve lines of four badges (three room badges and a sub flair)
/// fit under the cap of 16 with a picture each. one picture per badge made it 4 lines.
#[test]
fn twelve_lines_of_four_badges_each_keep_their_badges_inside_tmux() {
    let store = tmux_store_with_runs(&[&[MOD_ART, MOD_ART, MOD_ART, FLAIR]]);
    let a = mods_with_flair(3, 12);
    let rows = chat(&a, EmoteMode::Term(&store), 14);
    let lines: Vec<&String> = rows.iter().filter(|r| r.contains("hello")).collect();
    assert_eq!(lines.len(), 12, "{rows:?}");
    for l in lines {
        assert!(l.contains('\u{a0}') && !l.contains('M'), "{l:?}");
        // four slots of two cells, the picture's cells, then the name: nothing moved
        assert!(
            l.starts_with("\u{a0}\u{a0}\u{a0}\u{a0}\u{a0}\u{a0}\u{a0}\u{a0}"),
            "{l:?}"
        );
    }
}

/// the run is its letters in the same slots until its picture is ready, and is drawn as the picture
/// once it lands, whether the picture was late or one more badge (the sub flair) came to the run late.
#[test]
fn a_composed_run_is_drawn_when_its_picture_arrives_late() {
    let mut store = tmux_store_with_runs(&[]);
    let mut a = mods_say(1, "hello");
    a.channels[0].messages[0].badges =
        vec![heatsync_core::Badge::from_name("moderator", 1).unwrap(); 2];
    let line = |a: &App, s: &EmoteStore| {
        chat(a, EmoteMode::Term(s), 3)
            .into_iter()
            .find(|r| r.contains("hello"))
            .expect("the line")
    };
    let before = line(&a, &store);
    assert!(
        before.contains("M M") && !before.contains('\u{a0}'),
        "{before:?}"
    );
    store.test_ready_sixel(&run(&[MOD_ART, MOD_ART]), &[60]);
    let after = line(&a, &store);
    assert!(
        after.contains('\u{a0}') && !after.contains('M'),
        "{after:?}"
    );
    assert_eq!(
        after.find("u hello"),
        before.find("u hello"),
        "the name did not move when the picture landed"
    );
    // the flair lands: the run is three pictures long and is another picture, not the old one
    a.badges.extra.seed_flair(5, Some(FLAIR));
    a.channels[0].messages[0].uid = Some("5".into());
    let wider = line(&a, &store);
    assert!(
        wider.contains("M M") && !wider.contains('\u{a0}'),
        "{wider:?}"
    );
    store.test_ready_sixel(&run(&[MOD_ART, MOD_ART, FLAIR]), &[60]);
    let done = line(&a, &store);
    assert!(done.contains('\u{a0}') && !done.contains('M'), "{done:?}");
}

/// a run is asked for as one picture, and its badges one by one only when that picture could not be built.
#[test]
fn a_run_is_asked_for_whole_and_each_badge_only_after_it_failed() {
    let mut a = mods_say(1, "hello");
    a.channels[0].messages[0].badges =
        vec![heatsync_core::Badge::from_name("moderator", 1).unwrap(); 2];
    let (single, whole) = (
        crate::emote::render::badge_key(MOD_ART),
        run(&[MOD_ART, MOD_ART]),
    );
    // the screen's tick asks for the run alone
    let mut owned = Some(tmux_store_with_runs(&[]));
    let ch = &a.channels[0];
    let m = ch.messages.back().unwrap();
    a.badges.request(
        &mut owned,
        &None,
        ch,
        m,
        Default::default(),
        Default::default(),
    );
    let store = owned.unwrap();
    assert!(store.test_asked(&whole) && !store.test_asked(&single));
    // drawn while it loads: letters, and no single asked for
    let mut store = tmux_store_with_runs(&[]);
    store.test_loading(&whole);
    let rows = chat(&a, EmoteMode::Term(&store), 3);
    assert!(rows.iter().any(|r| r.contains("M M")), "{rows:?}");
    store.pump();
    assert!(
        !store.test_asked(&single),
        "a run on its way asks for no single"
    );
    // it could not be built: each badge has its own picture, asked for at the next pump
    store.test_fail(&whole);
    let rows = chat(&a, EmoteMode::Term(&store), 3);
    assert!(rows.iter().any(|r| r.contains("M M")), "{rows:?}");
    store.pump();
    assert!(store.test_asked(&single));
    store.test_ready_sixel(&single, &[60]);
    let rows = chat(&a, EmoteMode::Term(&store), 3);
    let l = rows.iter().find(|r| r.contains("hello")).expect("the line");
    assert!(l.contains('\u{a0}') && !l.contains('M'), "{l:?}");
    // a run no one asked for is asked for by the layout that found it missing
    let mut store = tmux_store_with_runs(&[]);
    chat(&a, EmoteMode::Term(&store), 3);
    store.pump();
    assert!(store.test_asked(&whole));
}

// ---- a video's still: the last picture of the frame, never at an emote's or a badge's cost ----

/// the picture a youtube link of this id is asked for and drawn by, in the 28x8 block a 40-column pane gets.
fn still(id: &str) -> String {
    crate::emote::stillkey::still_key(&crate::still::fetch_url(id).unwrap(), 28, 8)
}

const VIDEO_A: &str = "https://youtu.be/aaaaaaaaaaa";
const VIDEO_B: &str = "https://youtu.be/bbbbbbbbbbb";

/// the first tab: `emotes` lines of one emote each, then one line per link, the last link the newest.
fn says(emotes: usize, links: &[&str]) -> App {
    let mut a = crate::special::tests::app();
    a.focus = 0;
    a.emotes[0] = EmoteSet::from_list([kappa()]).into();
    a.previews.on = true;
    a.channels[0].messages.clear();
    let lines = (0..emotes)
        .map(|i| format!("Kappa {i}"))
        .chain(links.iter().map(|l| l.to_string()));
    for text in lines {
        let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "u", &text, 1);
        m.extra.send = None;
        m.extra.sent = None;
        a.channels[0].record(m, 1);
    }
    a
}

/// a store whose stills of these videos are built.
fn store_with_stills(tmux: bool, videos: &[&str]) -> EmoteStore {
    let mut s = EmoteStore::test_store(8, 16);
    s = if tmux {
        s.test_in_tmux()
    } else {
        s.test_flattening()
    };
    s.test_ready_sixel("u/Kappa", &[60]);
    for v in videos {
        s.test_ready_sixel(&still(&v[v.len() - 11..]), &[60]);
    }
    s.begin_frame();
    s
}

/// (rows holding a picture's cells, the row each link's text is on) of the chat drawn 40 wide, 60 tall.
fn picture_rows(a: &App, s: &EmoteStore) -> (usize, Vec<usize>) {
    let rows = chat(a, EmoteMode::Term(s), 60);
    let pics = rows.iter().filter(|r| r.contains('\u{a0}')).count();
    let at = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.contains("youtu.be"))
        .map(|(i, _)| i)
        .collect();
    (pics, at)
}

/// the 16 pictures tmux keeps are all emotes: the newest link still gets one of them, from the OLDEST line on the
/// screen (it shows its emote as a word); every other emote line keeps its picture. a link in a lively room
/// used to stay a bare link for good, the frame never having a picture to spare.
#[test]
fn a_frame_full_of_emotes_gives_the_newest_still_one_slot_from_the_oldest_line() {
    let store = store_with_stills(true, &[VIDEO_A]);
    let a = says(TMUX, &[VIDEO_A]);
    let (pics, links) = picture_rows(&a, &store);
    assert_eq!(
        pics,
        (TMUX - 1) * 2 + 8,
        "fifteen emote lines keep their picture (two rows each), and the still's eight rows"
    );
    assert_eq!(links, vec![51], "the link, then the picture's eight rows");
    let rows = chat(&a, EmoteMode::Term(&store), 60);
    assert!(
        rows.iter().any(|r| r.contains("Kappa 0")),
        "the oldest line says its emote's word"
    );
    // the cap holds: never more pictures than tmux keeps
    assert!(pics / 2 <= TMUX + 4);
}

/// with room to spare the newest line gets its still, and the emotes keep every picture they had.
#[test]
fn a_still_takes_what_the_emotes_left() {
    let store = store_with_stills(true, &[VIDEO_A]);
    let a = says(10, &[VIDEO_A]);
    let (pics, links) = picture_rows(&a, &store);
    assert_eq!(
        pics,
        10 * 2 + 8,
        "ten emote lines and the still's eight rows"
    );
    assert_eq!(links, vec![51], "the link, then the picture's eight rows");
}

/// five to spare, two stills asked, one given to each; with one to spare only the newest line's.
#[test]
fn the_newest_line_is_given_the_spare_first() {
    let store = store_with_stills(true, &[VIDEO_A, VIDEO_B]);
    let (pics, links) = picture_rows(&says(15, &[VIDEO_A, VIDEO_B]), &store);
    assert_eq!(pics, 15 * 2 + 8, "one still, not two");
    assert_eq!(
        links,
        vec![50, 51],
        "the older link has no rows, the newer has its picture below it"
    );
    let (pics, links) = picture_rows(&says(10, &[VIDEO_A, VIDEO_B]), &store);
    assert_eq!(pics, 10 * 2 + 2 * 8, "room for both");
    assert_eq!(links, vec![42, 51]);
}

/// where tmux keeps no count (kitty, iterm, plain sixel, the console) every still that can be drawn is.
#[test]
fn without_a_cap_every_video_has_its_still() {
    let store = store_with_stills(false, &[VIDEO_A, VIDEO_B]);
    let (pics, links) = picture_rows(&says(TMUX, &[VIDEO_A, VIDEO_B]), &store);
    assert_eq!(pics, TMUX * 2 + 2 * 8);
    assert_eq!(links.len(), 2);
}

/// a link from the archive's history, loaded at start: the lines below it (live ones, here) hold every
/// picture the cap allows, so it is past the edge of the budget. it still has its still: the newest video of the
/// frame is given the one picture kept for it, and its emotes (it has none here) stay words.
#[test]
fn a_history_link_under_a_full_frame_still_gets_its_still_inside_tmux() {
    let store = store_with_stills(true, &[VIDEO_A]);
    let mut a = says(TMUX, &[]);
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "wollip", VIDEO_A, 1);
    m.extra.send = None;
    m.extra.sent = None;
    m.extra.ts = 1; // a history line: it goes in by its time, behind everything live
    m.id = Some("h1".into());
    a.channels[0].backfill("x_7", vec![m]);
    let (pics, links) = picture_rows(&a, &store);
    println!("pictured rows {pics}, link rows {links:?}");
    assert_eq!(
        pics,
        (TMUX - 1) * 2 + 8,
        "the still's eight rows, and the oldest emote line gave its picture for it"
    );
    assert_eq!(links.len(), 1, "{links:?}");
}

/// the switch (`link_previews`) off, or a text terminal: just the link.
#[test]
fn no_rows_with_the_switch_off_or_in_a_text_terminal() {
    let store = store_with_stills(false, &[VIDEO_A]);
    let mut a = says(0, &[VIDEO_A]);
    a.previews.on = false;
    let (pics, links) = picture_rows(&a, &store);
    assert_eq!(
        (pics, links),
        (0, vec![59]),
        "off: nothing is asked, nothing held"
    );
    a.previews.on = true;
    a.alerts.streamer = true;
    assert_eq!(
        picture_rows(&a, &store).1,
        vec![59],
        "streamer mode holds it back"
    );
    a.alerts.streamer = false;
    let rows = chat(&a, EmoteMode::Text, 60);
    assert_eq!(
        rows.iter().position(|r| r.contains("youtu.be")),
        Some(59),
        "text tier: the link alone"
    );
}

/// a picture still on its way holds its rows empty; one that failed holds none. the line below never moves
/// when it lands.
#[test]
fn rows_are_held_while_it_loads_and_given_back_when_it_failed() {
    let mut store = store_with_stills(false, &[]);
    let a = says(0, &[VIDEO_A]);
    let (pics, links) = picture_rows(&a, &store);
    assert_eq!(
        (pics, links),
        (0, vec![51]),
        "eight empty rows under the link"
    );
    store.test_fail(&still("aaaaaaaaaaa"));
    assert_eq!(
        picture_rows(&a, &store).1,
        vec![59],
        "failed: the rows are gone"
    );
    store.test_ready_sixel(&still("aaaaaaaaaaa"), &[60]);
    store.begin_frame();
    assert_eq!(
        picture_rows(&a, &store).1,
        vec![51],
        "and landed where they were held"
    );
}
