//! the platform mark as the platform's logo (`layout/marklogo.rs`): a picture where the terminal draws pictures,
//! the letters everywhere else, never a line that moves when the picture lands. twitch and kick draw as pictures;
//! youtube's icon must link to youtube content: it draws only on a line with a video to open (a click on it opens the
//! video), else it stays `[Y]`. a send to
//! several chats wears the mark of each chat it is known in, side by side; `[H]` is gone.

use crate::badgepics::{BadgePics, BadgeView};
use crate::emote::logo;
use crate::emote::render::{mark_key, EmoteStore};
use crate::layout::{layout_message, EmoteMode, Look, RowPlan};
use heatsync_core::emote::EmoteSet;
use heatsync_core::sendfold::Sent;
use heatsync_core::{Channel, Message, Platform};

fn said(p: Platform) -> Message {
    let mut m = crate::sendmark::stand_in(p, "x_7", "amy", "gg", 1);
    m.extra.send = None;
    m.extra.sent = None;
    m.extra.mine = false;
    m.id = Some("a1".into());
    m
}

/// a row that is one send to these chats
fn sent_to(first: Platform, on: &[Platform]) -> Message {
    let mut m = said(first);
    m.extra.sent = Some(Sent {
        id: "s1".into(),
        legs: on.to_vec(),
        copies: Vec::new(),
        told: 0,
        named: 0,
    });
    m
}

fn rows(
    m: &Message,
    mode: EmoteMode,
    pictures: bool,
    held: bool,
    pics: &BadgePics,
    ch: &Channel,
) -> Vec<RowPlan> {
    let look = Look {
        tag_platform: true,
        badges: pictures.then_some(BadgeView { pics, ch, held }),
        ..Look::default()
    };
    layout_message(m, &EmoteSet::new(), mode, 60, &look)
}

fn text(r: &[RowPlan]) -> String {
    r[0].line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// 8x16 cells: twitch and kick are two cells wide.
fn store(ready: &[Platform]) -> EmoteStore {
    let mut s = EmoteStore::test_store(8, 16);
    for p in ready {
        s.test_ready(&mark_key(logo::url(*p)), logo::cells(*p, 8, 16), &[100]);
    }
    s
}

fn fixture() -> (BadgePics, Channel) {
    (
        BadgePics::new(true),
        Channel::new("x_7", Platform::Twitch, 10),
    )
}

#[test]
fn twitch_and_kick_are_their_logo_where_pictures_draw() {
    let (pics, ch) = fixture();
    for p in [Platform::Twitch, Platform::Kick] {
        let s = store(&[p]);
        let r = rows(&said(p), EmoteMode::Term(&s), true, false, &pics, &ch);
        let places: Vec<_> = r[0].places.iter().map(|x| (x.col, x.w)).collect();
        assert_eq!(places, [(0, 2)], "{p:?}: the picture, at the row's start");
        assert_eq!(r[0].places[0].key, mark_key(logo::url(p)));
        assert!(!text(&r).contains('['), "{p:?}: {:?}", text(&r));
        assert_eq!(r[0].h, 1, "a mark never makes a row taller");
        // the name follows the picture and the one blank after the last mark: no gap added
        assert!(text(&r).starts_with("  "), "{:?}", text(&r));
    }
}

/// 8x16 cells: youtube's wider icon is three
fn yt_store() -> EmoteStore {
    let mut s = EmoteStore::test_store(8, 16);
    s.test_ready(
        &mark_key(logo::url(Platform::Youtube)),
        logo::cells(Platform::Youtube, 8, 16),
        &[100],
    );
    s
}

// a channel page is youtube content: a youtube line with no video of its own still draws the icon, linking the tab's
// live video, else its channel; a twitch row of a send that also reached youtube takes the tab's
#[test]
fn youtube_falls_back_to_the_tabs_video_then_the_channel() {
    const UC: &str = "UCaaaaaaaaaaaaaaaaaaaaaa";
    let (pics, ch) = fixture();
    let s = store(&[Platform::Twitch, Platform::Youtube]);
    let draw = |m: &Message, tab: (&str, &str)| {
        let look = Look {
            tag_platform: true,
            badges: Some(BadgeView {
                pics: &pics,
                ch: &ch,
                held: false,
            }),
            yt_tab: tab,
            ..Look::default()
        };
        let r = layout_message(m, &EmoteSet::new(), EmoteMode::Term(&s), 60, &look);
        (r[0].places.len(), logo::link_of(m, tab))
    };
    let mut yt = said(Platform::Youtube);
    yt.extra.channel = UC.into();
    assert_eq!(
        draw(&yt, ("", "")),
        (1, Some(format!("https://www.youtube.com/channel/{UC}")))
    );
    assert_eq!(
        draw(&yt, (UC, "dQw4w9WgXcQ")),
        (
            1,
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ".into())
        )
    );
    let multi = sent_to(Platform::Twitch, &[Platform::Twitch, Platform::Youtube]);
    let (pictures, link) = draw(&multi, (UC, ""));
    assert_eq!(pictures, 2, "twitch's and youtube's");
    assert_eq!(link, Some(format!("https://www.youtube.com/channel/{UC}")));
    // no video and no channel anywhere: the letter
    assert_eq!(draw(&said(Platform::Youtube), ("", "")), (0, None));
}

#[test]
fn youtube_is_its_icon_with_a_video_to_open_and_the_letter_without() {
    let (pics, ch) = fixture();
    let s = yt_store();
    // no video on the line: its icon would link nowhere, so the letter
    let r = rows(
        &said(Platform::Youtube),
        EmoteMode::Term(&s),
        true,
        false,
        &pics,
        &ch,
    );
    assert!(text(&r).starts_with("[Y] "), "{:?}", text(&r));
    assert!(r[0].places.is_empty());
    // a video id of the wrong shape: the same
    let mut m = said(Platform::Youtube);
    m.extra.video = "dQw4w9WgXc?".into();
    let r = rows(&m, EmoteMode::Term(&s), true, false, &pics, &ch);
    assert!(text(&r).starts_with("[Y] "), "{:?}", text(&r));
    // a valid one: the icon, at its own width, and a click on its cells opens the video
    m.extra.video = "dQw4w9WgXcQ".into();
    let r = rows(&m, EmoteMode::Term(&s), true, false, &pics, &ch);
    let places: Vec<_> = r[0].places.iter().map(|x| (x.col, x.w)).collect();
    assert_eq!(places, [(0, 3)], "the icon, wider than twitch's and kick's");
    assert!(!text(&r).contains('['), "{:?}", text(&r));
    let spots: Vec<(u16, &[crate::layout::Place])> = vec![(5, r[0].places.as_slice())];
    let url = logo::link_of(&m, ("", "")).unwrap();
    let hit = crate::mouse::logo_hit(&spots, &url).expect("the icon is a link");
    assert_eq!((hit.y, hit.x0, hit.x1), (5, 0, 3));
    assert!(
        matches!(hit.what, crate::mouse::What::Link(u) if u == "https://www.youtube.com/watch?v=dQw4w9WgXcQ")
    );
    // a row with only twitch's picture has no youtube link to click
    let t = store(&[Platform::Twitch]);
    let r = rows(
        &said(Platform::Twitch),
        EmoteMode::Term(&t),
        true,
        false,
        &pics,
        &ch,
    );
    let spots: Vec<(u16, &[crate::layout::Place])> = vec![(5, r[0].places.as_slice())];
    assert!(crate::mouse::logo_hit(&spots, &url).is_none());
    // no pictures: letters, and nothing to click
    let none = rows(&m, EmoteMode::Text, false, false, &pics, &ch);
    assert!(text(&none).starts_with("[Y] "), "{:?}", text(&none));
}

#[test]
fn the_picture_landing_moves_nothing() {
    let (pics, ch) = fixture();
    for p in [Platform::Twitch, Platform::Kick] {
        let (wait, done) = (store(&[]), store(&[p]));
        let (a, b) = (
            rows(&said(p), EmoteMode::Term(&wait), true, false, &pics, &ch),
            rows(&said(p), EmoteMode::Term(&done), true, false, &pics, &ch),
        );
        assert!(a[0].places.is_empty() && b[0].places.len() == 1);
        assert_eq!(a[0].line.width(), b[0].line.width(), "{p:?}");
        // until it lands the letter holds the first cell
        assert!(text(&a).starts_with(p.letter()), "{p:?}: {:?}", text(&a));
    }
}

#[test]
fn letters_where_pictures_do_not_draw() {
    let (pics, ch) = fixture();
    let m = said(Platform::Kick);
    let s = store(&[Platform::Kick]);
    let off = rows(&m, EmoteMode::Term(&s), false, false, &pics, &ch);
    assert!(text(&off).starts_with("[K] "), "{:?}", text(&off));
    let txt = rows(&m, EmoteMode::Text, true, false, &pics, &ch);
    assert!(text(&txt).starts_with("[K] "), "{:?}", text(&txt));
    let held = rows(&m, EmoteMode::Term(&s), true, true, &pics, &ch);
    assert!(text(&held).starts_with("[K] "), "{:?}", text(&held));
    assert!(off[0].places.is_empty() && txt[0].places.is_empty() && held[0].places.is_empty());
}

// inside tmux's own sixel pictures are counted, and the mark is one of a line's pictures like its badges: the
// logo wherever the line has pictures, the letters on a line the budget gave none (`held`)
#[test]
fn under_tmuxs_picture_cap_a_mark_is_its_logo_where_the_line_has_pictures() {
    let (pics, ch) = fixture();
    let mut s = EmoteStore::test_store(8, 16).test_in_tmux();
    s.test_ready(
        &mark_key(logo::url(Platform::Twitch)),
        logo::cells(Platform::Twitch, 8, 16),
        &[100],
    );
    assert!(s.picture_cap().is_some(), "the test store is under a cap");
    let m = said(Platform::Twitch);
    let r = rows(&m, EmoteMode::Term(&s), true, false, &pics, &ch);
    let places: Vec<_> = r[0].places.iter().map(|x| (x.col, x.w)).collect();
    assert_eq!(
        places,
        [(0, 2)],
        "the logo, as outside tmux: {:?}",
        text(&r)
    );
    // the line does not move when the budget takes the picture away: letters in the same columns
    let held = rows(&m, EmoteMode::Term(&s), true, true, &pics, &ch);
    assert!(text(&held).starts_with("[T] "), "{:?}", text(&held));
    assert!(held[0].places.is_empty());
}

#[test]
fn cells_under_12px_tall_keep_the_letters() {
    let (pics, ch) = fixture();
    let mut s = EmoteStore::test_store(6, 11);
    s.test_ready(&mark_key(logo::url(Platform::Twitch)), 2, &[100]);
    let r = rows(
        &said(Platform::Twitch),
        EmoteMode::Term(&s),
        true,
        false,
        &pics,
        &ch,
    );
    assert!(text(&r).starts_with("[T] "), "{:?}", text(&r));
}

#[test]
fn a_send_to_several_chats_wears_each_chats_logo_side_by_side_and_no_h() {
    let (pics, ch) = fixture();
    let m = sent_to(Platform::Kick, &[Platform::Twitch, Platform::Kick]);
    let s = store(&[Platform::Twitch, Platform::Kick]);
    let r = rows(&m, EmoteMode::Term(&s), true, false, &pics, &ch);
    let places: Vec<_> = r[0].places.iter().map(|x| (x.col, x.key.clone())).collect();
    assert_eq!(
        places,
        [
            (0, mark_key(logo::url(Platform::Twitch))),
            (2, mark_key(logo::url(Platform::Kick))),
        ],
        "twitch then kick, flush against each other"
    );
    assert!(!text(&r).contains("[H]"));
    // the letters where pictures do not draw: [T][K]
    let none = rows(&m, EmoteMode::Text, false, false, &pics, &ch);
    assert!(text(&none).starts_with("[T][K] "), "{:?}", text(&none));
    // a youtube leg among them keeps its letter beside the pictures
    let m = sent_to(Platform::Twitch, &[Platform::Twitch, Platform::Youtube]);
    let r = rows(&m, EmoteMode::Term(&s), true, false, &pics, &ch);
    assert_eq!(r[0].places.len(), 1);
    assert!(text(&r).contains("[Y] "), "{:?}", text(&r));
}

#[test]
fn a_send_the_server_only_counts_draws_the_one_chat_it_was_seen_in() {
    let (pics, ch) = fixture();
    let mut m = said(Platform::Twitch);
    m.extra.sent = Some(Sent {
        id: "s1".into(),
        legs: vec![Platform::Twitch],
        copies: Vec::new(),
        told: 2,
        named: 0,
    });
    let r = rows(&m, EmoteMode::Text, false, false, &pics, &ch);
    assert!(
        text(&r).starts_with("[T] "),
        "never a guess, never [H]: {:?}",
        text(&r)
    );
}

#[test]
fn a_send_wears_the_logo_of_each_chat_the_server_names() {
    use heatsync_core::sendfold::chat_bit;
    let (pics, ch) = fixture();
    let sent = |named: u8, told: u32| {
        let mut m = said(Platform::Twitch);
        m.extra.sent = Some(Sent {
            id: "s1".into(),
            legs: vec![Platform::Twitch],
            copies: Vec::new(),
            told,
            named,
        });
        m
    };
    // twitch and kick named: both, in order, by letters where no picture draws and by logos where it does
    let both = sent(chat_bit(Platform::Kick) | chat_bit(Platform::Twitch), 2);
    let r = rows(&both, EmoteMode::Text, false, false, &pics, &ch);
    assert!(text(&r).starts_with("[T][K] "), "{:?}", text(&r));
    let s = store(&[Platform::Twitch, Platform::Kick]);
    let r = rows(&both, EmoteMode::Term(&s), true, false, &pics, &ch);
    let places: Vec<_> = r[0].places.iter().map(|x| (x.col, x.w)).collect();
    assert_eq!(
        places,
        [(0, 2), (2, 2)],
        "a picture for each chat, side by side"
    );
    assert_eq!(r[0].places[1].key, mark_key(logo::url(Platform::Kick)));
    // two twitch channels are legs 2 and chats [twitch]: one logo
    let twice = sent(chat_bit(Platform::Twitch), 2);
    let r = rows(&twice, EmoteMode::Text, false, false, &pics, &ch);
    assert!(text(&r).starts_with("[T] "), "{:?}", text(&r));
    // a row seen on kick that names twitch and kick wears both, its own among them
    let mut seen_on_kick = sent(chat_bit(Platform::Twitch) | chat_bit(Platform::Kick), 0);
    seen_on_kick.platform = Platform::Kick;
    let r = rows(&seen_on_kick, EmoteMode::Text, false, false, &pics, &ch);
    assert!(text(&r).starts_with("[T][K] "), "{:?}", text(&r));
}

/// a store where the platform's logo is ready both plain and on its black square
fn store_both(p: Platform) -> EmoteStore {
    let mut s = store(&[p]);
    s.test_ready(
        &mark_key(logo::url_on_black(p)),
        logo::cells(p, 8, 16),
        &[100],
    );
    s
}

// the house rule for a filled row: the logo stands on a black square, as the name on its cutout. every fill kind
// (olive, stream, purple, navy, teal, green, and the red of a line aimed at you) and every platform; a plain row and
// a striped one keep the clear pixels
#[test]
fn a_logo_on_a_filled_row_is_the_picture_on_its_black_square() {
    use heatsync_core::{Note, NoteKind as K};
    let (pics, ch) = fixture();
    for p in [Platform::Twitch, Platform::Kick] {
        let s = store_both(p);
        let key = |m: &Message, me: &[String]| {
            let look = Look {
                tag_platform: true,
                badges: Some(BadgeView {
                    pics: &pics,
                    ch: &ch,
                    held: false,
                }),
                me: crate::layout::Names::all(me),
                ..Look::default()
            };
            let r = layout_message(m, &EmoteSet::new(), EmoteMode::Term(&s), 60, &look);
            assert_eq!(
                r[0].places.len(),
                1,
                "{p:?}: the logo is drawn: {:?}",
                text(&r)
            );
            r[0].places[0].key.clone()
        };
        for kind in [
            K::Live,
            K::Offline,
            K::Category,
            K::Hype,
            K::Raid,
            K::Sub,
            K::Redeem,
            K::ModAnniv,
        ] {
            let mut m = said(p);
            m.user = "knut".into();
            m.note = Some(Note {
                kind,
                what: "x".into(),
            });
            assert_eq!(
                key(&m, &[]),
                mark_key(logo::url_on_black(p)),
                "{p:?} {kind:?}"
            );
        }
        let mut aimed = said(p);
        aimed.text = "hello @me".into();
        assert_eq!(key(&aimed, &["me".into()]), mark_key(logo::url_on_black(p)));
        // said plainly, it is the plain logo
        assert_eq!(key(&said(p), &["me".into()]), mark_key(logo::url(p)));
    }
}
