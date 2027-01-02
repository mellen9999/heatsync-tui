use super::*;
use crate::emote::render::EmoteStore;
use crate::layout::layout_message;
use heatsync_core::emote::EmoteSet;
use serde_json::json;

const SUB12: &str = "https://static-cdn.jtvnw.net/badges/v1/sub12/2";
const MOD: &str = "https://static-cdn.jtvnw.net/badges/v1/mod/2";

fn twitch_map() -> Map {
    Map::twitch(&json!({"badges": {
        "subscriber/12": SUB12,
        "moderator/1": MOD,
        "vip/1": "https://evil.example/vip.png",
    }}))
}

fn kick_map() -> Map {
    Map::kick(&json!({"subscriber": [
        {"months": 6, "url": "/b/kick/6"},
        {"months": 1, "url": "/b/kick/1"},
        {"months": 3, "url": "/b/kick/3"},
        {"months": 9, "url": "https://evil.example/x.png"},
    ]}))
}

fn badge(name: &str, ver: u16) -> Badge {
    Badge::from_name(name, ver).unwrap()
}

fn kick_sub(count: u16) -> Badge {
    Badge {
        count,
        ..badge("subscriber", 1)
    }
}

#[test]
fn twitch_picture_is_picked_by_set_and_version() {
    let m = twitch_map();
    assert_eq!(
        m.url(Platform::Twitch, &badge("subscriber", 12)),
        Some(SUB12)
    );
    assert_eq!(m.url(Platform::Twitch, &badge("moderator", 1)), Some(MOD));
    // another tier of the same set is a different picture, or none: never the wrong one
    assert_eq!(m.url(Platform::Twitch, &badge("subscriber", 9)), None);
    // a set the room's map doesn't carry stays a letter
    assert_eq!(m.url(Platform::Twitch, &badge("enchantedbigboi", 1)), None);
    // a url off twitch's cdn is never kept
    assert_eq!(m.url(Platform::Twitch, &badge("vip", 1)), None);
}

#[test]
fn kick_subscriber_takes_the_highest_tier_at_or_below_its_months() {
    let m = kick_map();
    let at = |n| {
        m.url(Platform::Kick, &kick_sub(n))
            .map(|u| u.rsplit('/').next().unwrap())
    };
    assert_eq!(at(1), Some("1"));
    assert_eq!(at(2), Some("1"));
    assert_eq!(at(5), Some("3"));
    assert_eq!(at(6), Some("6"));
    assert_eq!(at(200), Some("6"));
    // no months sent: no tier is claimed
    assert_eq!(at(0), None);
    // only a subscriber has tiers; and a url off our mirror is never kept
    assert_eq!(m.url(Platform::Kick, &badge("moderator", 1)), None);
    assert_eq!(m.tiers.len(), 3);
}

#[test]
fn the_kick_months_and_the_twitch_set_survive_the_wire() {
    let kick = heatsync_core::proto::badges_from(Some(&json!([
        {"name": "subscriber", "version": "1", "count": 7}
    ])));
    assert_eq!((kick[0].kind, kick[0].count), (BadgeKind::Subscriber, 7));
    let tw = heatsync_core::proto::badges_from(Some(&json!("subscriber/12,bits-leader/100")));
    assert_eq!((tw[0].set, tw[0].ver), ("subscriber", 12));
    assert_eq!(tw[1].set, "bits-leader");
}

#[test]
fn letters_ask_for_nothing_and_a_room_is_asked_once_per_ttl() {
    let mut off = BadgePics::new(false);
    assert!(!off.want(Platform::Twitch, "x_7"));
    assert!(off.rooms.is_empty());

    let mut on = BadgePics::new(true);
    assert!(!on.want(Platform::Youtube, "vid"), "youtube has no map");
    assert!(on.want(Platform::Twitch, "X_7"));
    assert!(!on.want(Platform::Twitch, "x_7"), "already coming");
    on.tx
        .send((Platform::Twitch, "x_7".into(), Some(twitch_map())))
        .unwrap();
    on.pump();
    assert!(!on.want(Platform::Twitch, "x_7"), "fresh");
    let later = Instant::now() + TTL;
    assert!(
        on.want_at(Platform::Twitch, "x_7", later),
        "stale after the ttl"
    );
    // a failed ask keeps the last good map and waits before trying again
    on.tx.send((Platform::Twitch, "x_7".into(), None)).unwrap();
    on.pump();
    let room = &on.rooms[&(Platform::Twitch, "x_7".into())];
    assert!(room.map.is_some() && !room.busy);
    assert!(!on.want(Platform::Twitch, "x_7"));
}

#[test]
fn no_graphics_tier_asks_for_nothing() {
    let mut on = BadgePics::new(true);
    let ch = Channel::new("x_7", Platform::Twitch, 10);
    on.sweep(false, &[ch]);
    assert!(on.rooms.is_empty());
}

#[test]
fn rooms_kept_are_bounded() {
    let mut on = BadgePics::new(true);
    for i in 0..MAX_ROOMS + 10 {
        let name = format!("c{i}");
        if on.want(Platform::Twitch, &name) {
            on.tx
                .send((Platform::Twitch, name, Some(Map::default())))
                .unwrap();
            on.pump();
        }
    }
    assert!(on.rooms.len() <= MAX_ROOMS);
}

fn msg(platform: Platform, badges: Vec<Badge>) -> Message {
    Message {
        platform,
        user: "u".into(),
        text: "hi".into(),
        color: None,
        badges,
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

/// 8x16 cells: a badge slot is 2 cells.
fn store(ready: &[&str]) -> EmoteStore {
    let mut s = EmoteStore::test_store(8, 16);
    for u in ready {
        s.test_ready(&badge_key(u), 2, &[100]);
    }
    s
}

struct Fixture {
    pics: BadgePics,
    ch: Channel,
}

fn fixture(platform: Platform, map: Option<Map>) -> Fixture {
    let mut pics = BadgePics::new(true);
    let ch = Channel::new("room", platform, 10);
    if let Some(m) = map {
        pics.seed(platform, "room", m);
    }
    Fixture { pics, ch }
}

fn lay_out(
    f: &Fixture,
    m: &Message,
    mode: EmoteMode,
    pictures: bool,
) -> Vec<crate::layout::RowPlan> {
    let look = Look {
        badges: pictures.then_some(BadgeView {
            pics: &f.pics,
            ch: &f.ch,
            held: false,
        }),
        ..Look::default()
    };
    layout_message(m, EmoteSet::none(), mode, 40, &look)
}

fn mod_sub() -> Vec<Badge> {
    vec![badge("moderator", 1), badge("subscriber", 12)]
}

#[test]
fn a_line_with_badge_pictures_is_exactly_as_tall_as_without() {
    let f = fixture(Platform::Twitch, Some(twitch_map()));
    let s = store(&[MOD, SUB12]);
    let m = msg(Platform::Twitch, mod_sub());
    let rows = lay_out(&f, &m, EmoteMode::Term(&s), true);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].h, 1, "a badge never makes a row taller");
    let keys: Vec<_> = rows[0]
        .places
        .iter()
        .map(|p| (p.col, p.w, p.key.as_str()))
        .collect();
    assert_eq!(
        keys,
        [
            (0, 2, badge_key(MOD).as_str()),
            (2, 2, badge_key(SUB12).as_str())
        ]
    );
    let letters = lay_out(&f, &m, EmoteMode::Term(&s), false);
    assert_eq!(letters[0].h, rows[0].h);
}

#[test]
fn a_picture_landing_moves_nothing() {
    let f = fixture(Platform::Twitch, Some(twitch_map()));
    let m = msg(Platform::Twitch, mod_sub());
    let wait = store(&[]); // the map is here, the images are not
    let (a, b) = (
        lay_out(&f, &m, EmoteMode::Term(&wait), true),
        lay_out(&f, &m, EmoteMode::Term(&store(&[MOD, SUB12])), true),
    );
    assert!(a[0].places.is_empty() && b[0].places.len() == 2);
    assert_eq!(a[0].line.width(), b[0].line.width());
    // the same line before the map has landed at all, and when it never does
    let none = fixture(Platform::Twitch, None);
    let c = lay_out(&none, &m, EmoteMode::Term(&wait), true);
    assert_eq!(c[0].line.width(), b[0].line.width());
    // what follows the badges starts in the same column in every state
    let tail = |r: &[crate::layout::RowPlan]| {
        let t: String = r[0].line.spans.iter().map(|s| s.content.as_ref()).collect();
        t.find('u').unwrap()
    };
    assert_eq!(tail(&a), tail(&b));
    assert_eq!(tail(&c), tail(&b));
}

#[test]
fn a_letter_waiting_for_its_picture_holds_the_whole_slot() {
    let f = fixture(Platform::Twitch, None);
    let m = msg(Platform::Twitch, vec![badge("moderator", 1)]);
    let s = store(&[]);
    let rows = lay_out(&f, &m, EmoteMode::Term(&s), true);
    let text: String = rows[0]
        .line
        .spans
        .iter()
        .map(|s| s.content.as_ref())
        .collect();
    assert!(
        text.starts_with("M  u"),
        "{text:?}: letter, rest of the slot, a space"
    );
}

#[test]
fn letters_setting_and_text_tier_draw_one_cell_each_as_before() {
    let f = fixture(Platform::Twitch, Some(twitch_map()));
    let s = store(&[MOD, SUB12]);
    let m = msg(Platform::Twitch, mod_sub());
    for rows in [
        lay_out(&f, &m, EmoteMode::Term(&s), false),
        lay_out(&f, &m, EmoteMode::Text, true),
    ] {
        let text: String = rows[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(text.starts_with("MS u"), "{text:?}");
        assert!(rows[0].places.is_empty());
    }
}

#[test]
fn badges_that_can_never_have_a_picture_stay_one_cell() {
    let s = store(&[]);
    // youtube has none; a kick role heatsync does not serve is its letter alone, for the session
    for (platform, b, served) in [
        (Platform::Youtube, badge("moderator", 1), None),
        (Platform::Kick, badge("moderator", 1), Some(false)),
    ] {
        let mut f = fixture(platform, None);
        if let Some(yes) = served {
            f.pics.seed_roles(yes);
        }
        let rows = lay_out(&f, &msg(platform, vec![b]), EmoteMode::Term(&s), true);
        let text: String = rows[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(text[1..].starts_with(" u"), "{platform:?}: {text:?}");
    }
}

fn role_key(name: &str) -> String {
    badge_key(&role_url(BASE, name))
}

#[test]
fn every_kick_role_has_one_name_and_nothing_else_does() {
    let kinds = [
        BadgeKind::Broadcaster,
        BadgeKind::Moderator,
        BadgeKind::Vip,
        BadgeKind::Og,
        BadgeKind::Founder,
        BadgeKind::Staff,
        BadgeKind::Gifter,
        BadgeKind::Subscriber,
    ];
    let names: Vec<_> = kinds.iter().map(|k| kick_role(*k).unwrap()).collect();
    let mut unique = names.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), kinds.len(), "{names:?}");
    assert_eq!(names[6], "sub_gifter");
    assert_eq!(KICK_ROLES.len(), kinds.len());
    for k in [
        BadgeKind::Verified,
        BadgeKind::Member,
        BadgeKind::Bits,
        BadgeKind::Other('x'),
    ] {
        assert_eq!(kick_role(k), None, "{k:?}");
    }
    assert_eq!(
        role_url("https://h.test", "vip"),
        "https://h.test/badges/kick/vip.png"
    );
}

#[test]
fn a_served_kick_role_draws_its_picture_and_a_twitch_one_never_does() {
    let mut f = fixture(Platform::Kick, None);
    f.pics.seed_roles(true);
    let s = store(&[&role_url(BASE, "moderator")]);
    let rows = lay_out(
        &f,
        &msg(Platform::Kick, vec![badge("moderator", 1)]),
        EmoteMode::Term(&s),
        true,
    );
    assert_eq!(rows[0].places.len(), 1);
    assert!(rows[0].places[0].key.starts_with(&role_key("moderator")));
    // the same kind on twitch (no map yet) and youtube never gets a kick address
    for platform in [Platform::Twitch, Platform::Youtube] {
        let mut f = fixture(platform, None);
        f.pics.seed_roles(true);
        let pic = f.pics.pic(platform, "room", &badge("moderator", 1));
        assert!(!matches!(pic, Pic::At(_)), "{platform:?}");
    }
}

#[test]
fn a_role_not_answered_yet_holds_its_slot_and_one_not_served_is_its_letter() {
    let f = fixture(Platform::Kick, None);
    let b = badge("broadcaster", 1);
    assert_eq!(f.pics.pic(Platform::Kick, "room", &b), Pic::Coming);
    let mut f = fixture(Platform::Kick, None);
    f.pics.seed_roles(false);
    assert_eq!(f.pics.pic(Platform::Kick, "room", &b), Pic::Never);
}

#[test]
fn a_channels_own_subscriber_art_wins_over_the_generic_one() {
    let mut f = fixture(Platform::Kick, Some(kick_map()));
    f.pics.seed_roles(true);
    let s = store(&[&format!("{BASE}/b/kick/3"), &role_url(BASE, "subscriber")]);
    let key_of = |count| {
        let rows = lay_out(
            &f,
            &msg(Platform::Kick, vec![kick_sub(count)]),
            EmoteMode::Term(&s),
            true,
        );
        rows[0].places[0].key.clone()
    };
    assert!(key_of(5).starts_with(&format!("{BASE}/b/kick/3")));
    // a frame with no months (or a channel with no tiers) wears the generic picture
    assert!(key_of(0).starts_with(&role_key("subscriber")));
    let mut f = fixture(Platform::Kick, Some(Map::kick(&json!({}))));
    f.pics.seed_roles(true);
    assert_eq!(
        f.pics.pic(Platform::Kick, "room", &kick_sub(9)),
        Pic::At(&role_url(BASE, "subscriber"))
    );
}

#[test]
fn each_generic_picture_is_asked_once_a_run_and_never_in_letters_mode() {
    let mut p = BadgePics::new(true);
    assert_eq!(p.want_roles().len(), KICK_ROLES.len());
    assert!(p.want_roles().is_empty(), "asked, not asked again");
    // an answer settles it; nothing re-asks a no
    p.role_tx.send((0, false)).unwrap();
    p.pump();
    assert!(p.want_roles().is_empty());
    assert_eq!(p.roles[0].known, Known::No);
    assert!(BadgePics::new(false).want_roles().is_empty());
}

/// one local answer per connection, in order: (status line, content type, body).
fn serve_each(answers: Vec<(&'static str, &'static str, Vec<u8>)>) -> String {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for (status, ctype, body) in answers {
            let Ok((mut c, _)) = l.accept() else { return };
            let mut req = [0u8; 1024];
            let _ = c.read(&mut req);
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = c.write_all(head.as_bytes());
            let _ = c.write_all(&body);
        }
    });
    base
}

#[test]
fn a_404_or_a_page_in_place_of_the_png_keeps_the_letter_and_a_png_draws() {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(64, 64)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let base = serve_each(vec![
        ("404 Not Found", "text/plain", b"nope".to_vec()),
        (
            "200 OK",
            "text/html",
            b"<!doctype html><html></html>".to_vec(),
        ),
        ("200 OK", "image/png", png.into_inner()),
    ]);
    assert!(!probe(&base, "moderator"), "404");
    assert!(!probe(&base, "moderator"), "a 200 page that is no png");
    assert!(probe(&base, "moderator"), "a png");
}

#[test]
fn a_kick_subscriber_wears_the_tier_of_its_months() {
    let f = fixture(Platform::Kick, Some(kick_map()));
    let s = store(&[&format!("{BASE}/b/kick/3")]);
    let rows = lay_out(
        &f,
        &msg(Platform::Kick, vec![kick_sub(5)]),
        EmoteMode::Term(&s),
        true,
    );
    assert_eq!(rows[0].places.len(), 1);
    assert!(rows[0].places[0]
        .key
        .starts_with(&format!("{BASE}/b/kick/3")));
}

#[test]
fn at_most_three_badges_a_name() {
    let f = fixture(Platform::Twitch, None);
    let many: Vec<Badge> = ["moderator", "vip", "subscriber", "founder", "staff"]
        .iter()
        .map(|n| badge(n, 1))
        .collect();
    let rows = lay_out(
        &f,
        &msg(Platform::Twitch, many),
        EmoteMode::Term(&store(&[])),
        true,
    );
    let text: String = rows[0]
        .line
        .spans
        .iter()
        .map(|s| s.content.as_ref())
        .collect();
    assert!(text.starts_with("M V S  u"), "{text:?}");
}

#[test]
fn only_a_plain_room_name_is_ever_asked_for() {
    let mut on = BadgePics::new(true);
    for bad in ["", "a/b", "a b", "x?y=1", "../etc", "ü", &"a".repeat(65)] {
        assert!(!on.want(Platform::Twitch, bad), "{bad:?}");
        assert!(fetch(Platform::Twitch, bad).is_none(), "{bad:?}");
    }
    assert!(on.rooms.is_empty());
    assert!(on.want(Platform::Kick, "Nl_Demo1-2"));
}

#[test]
fn every_twitch_set_resolves_by_its_exact_wire_version() {
    let url = |p: &str| format!("https://static-cdn.jtvnw.net/badges/v1/{p}/2");
    let m = Map::twitch(&json!({"badges": {
        "predictions/blue-1": url("blue1"),
        "subscriber/3012": url("s3012"),
        "raging-wolf-helm/1": url("wolf"),
        "2026-game-badge/1": url("g26"),
    }}));
    let got = heatsync_core::proto::badges_from(Some(&json!(
        "predictions/blue-1,subscriber/3012,raging-wolf-helm/1,2026-game-badge/1"
    )));
    let urls: Vec<_> = got.iter().map(|b| m.url(Platform::Twitch, b)).collect();
    let want: Vec<_> = ["blue1", "s3012", "wolf", "g26"].map(url).to_vec();
    assert_eq!(
        urls,
        want.iter().map(|u| Some(u.as_str())).collect::<Vec<_>>()
    );
    // a version the map lacks stays a letter
    let pink = heatsync_core::proto::badges_from(Some(&json!("predictions/pink-2")));
    assert_eq!(m.url(Platform::Twitch, &pink[0]), None);
}

#[test]
fn a_set_the_room_has_no_picture_for_is_its_letter_alone_no_gap() {
    let text = |f: &Fixture, b: Badge| {
        let rows = lay_out(
            f,
            &msg(f.ch.platform, vec![b]),
            EmoteMode::Term(&store(&[])),
            true,
        );
        rows[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>()
    };
    let twitch = fixture(Platform::Twitch, Some(twitch_map()));
    assert!(text(&twitch, badge("enchantedbigboi", 1)).starts_with("E u"));
    // a kick room with no sub pictures of its own and no generic one served: its subscribers' S stays one cell
    let mut kick = fixture(Platform::Kick, Some(Map::kick(&json!({}))));
    kick.pics.seed_roles(false);
    assert!(text(&kick, kick_sub(6)).starts_with("S u"));
    // the map not landed yet: the slot is held for the picture that may come
    let early = fixture(Platform::Twitch, None);
    assert!(text(&early, badge("enchantedbigboi", 1)).starts_with("E  u"));
}

// ---- what a chatter wears beside the room's badges (extra.rs) ----

const FLAIR: &str = "https://static-cdn.jtvnw.net/badges/v1/flair/1";
const STV: &str = "https://cdn.7tv.app/badge/01ABC/2x.webp";

fn chatter(platform: Platform, badges: Vec<Badge>) -> Message {
    let mut m = msg(platform, badges);
    m.uid = Some("5".into());
    m
}

fn lay_with(
    f: &Fixture,
    m: &Message,
    mode: EmoteMode,
    stv: Option<&str>,
) -> Vec<crate::layout::RowPlan> {
    let user = crate::paints::UserLook {
        stv_badge: stv.map(str::to_string),
        ..Default::default()
    };
    let look = Look {
        badges: Some(BadgeView {
            pics: &f.pics,
            ch: &f.ch,
            held: false,
        }),
        user: Some(&user),
        ..Look::default()
    };
    layout_message(m, EmoteSet::none(), mode, 40, &look)
}

fn text_of(r: &[crate::layout::RowPlan]) -> String {
    r[0].line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn a_sub_flair_and_a_7tv_badge_draw_after_the_room_badges_with_the_name_a_gap_behind() {
    let mut f = fixture(Platform::Twitch, Some(twitch_map()));
    f.pics.extra.seed_flair(5, Some(FLAIR));
    let s = store(&[MOD, FLAIR, STV]);
    let m = chatter(Platform::Twitch, vec![badge("moderator", 1)]);
    let rows = lay_with(&f, &m, EmoteMode::Term(&s), Some(STV));
    let at: Vec<_> = rows[0].places.iter().map(|p| (p.col, p.w)).collect();
    assert_eq!(at, [(0, 2), (2, 2), (4, 2)], "mod, 7tv, then the flair");
    assert_eq!(rows[0].places[1].key, badge_key(STV));
    assert_eq!(rows[0].places[2].key, badge_key(FLAIR));
    assert!(
        text_of(&rows).starts_with("       u"),
        "{:?}",
        text_of(&rows)
    );
    // a chatter with a flair and no room badge at all keeps the gap before the name
    let bare = chatter(Platform::Twitch, Vec::new());
    let rows = lay_with(&f, &bare, EmoteMode::Term(&s), None);
    assert_eq!(rows[0].places.len(), 1);
    assert!(text_of(&rows).starts_with("   u"), "{:?}", text_of(&rows));
}

#[test]
fn an_extra_picture_landing_moves_nothing_and_a_chatter_with_none_costs_no_cell() {
    let mut f = fixture(Platform::Twitch, Some(twitch_map()));
    f.pics.extra.seed_flair(5, Some(FLAIR));
    let m = chatter(Platform::Twitch, Vec::new());
    let (a, b) = (
        lay_with(&f, &m, EmoteMode::Term(&store(&[])), None),
        lay_with(&f, &m, EmoteMode::Term(&store(&[FLAIR])), None),
    );
    assert!(a[0].places.is_empty() && b[0].places.len() == 1);
    assert_eq!(a[0].line.width(), b[0].line.width());
    // no flair: the line is what it was
    let g = fixture(Platform::Twitch, Some(twitch_map()));
    let none = lay_with(&g, &m, EmoteMode::Term(&store(&[])), None);
    assert!(none[0].places.is_empty());
    assert_eq!(
        none[0].line.width(),
        lay_out(&g, &m, EmoteMode::Term(&store(&[])), true)[0]
            .line
            .width()
    );
}

#[test]
fn letters_a_text_tier_and_each_switch_draw_no_extra_picture() {
    let mut f = fixture(Platform::Twitch, Some(twitch_map()));
    f.pics.extra.seed_flair(5, Some(FLAIR));
    let m = chatter(Platform::Twitch, Vec::new());
    let s = store(&[FLAIR]);
    let plain = lay_out(&f, &m, EmoteMode::Term(&s), false);
    assert!(plain[0].places.is_empty(), "badges=letters");
    let text = lay_with(&f, &m, EmoteMode::Text, None);
    assert!(text[0].places.is_empty() && !text_of(&text).starts_with(' '));
    f.pics.extra.set_flair(false);
    let off = lay_with(&f, &m, EmoteMode::Term(&s), None);
    assert!(off[0].places.is_empty());
    assert_eq!(off[0].line.width(), plain[0].line.width());
}

#[test]
fn the_screen_asks_the_loader_for_an_extra_picture_unless_letters_are_on() {
    let mut f = fixture(Platform::Twitch, Some(twitch_map()));
    f.pics.extra.seed_flair(5, Some(FLAIR));
    let m = chatter(Platform::Twitch, Vec::new());
    let mut st = Some(EmoteStore::test_store(8, 16));
    let fb = None;
    f.pics.request(
        &mut st,
        &fb,
        &f.ch,
        &m,
        crate::zebra::Under::default(),
        Lookups {
            stv: Some(STV),
            uid: None,
        },
    );
    let sent = st.as_ref().unwrap();
    assert!(sent.test_asked(&badge_key(FLAIR)) && sent.test_asked(&badge_key(STV)));
    let mut off = fixture(Platform::Twitch, Some(twitch_map()));
    off.pics.set_on(false);
    off.pics.extra.seed_flair(5, Some(FLAIR));
    let mut st = Some(EmoteStore::test_store(8, 16));
    off.pics.request(
        &mut st,
        &fb,
        &off.ch,
        &m,
        crate::zebra::Under::default(),
        Lookups::default(),
    );
    assert!(!st.as_ref().unwrap().test_asked(&badge_key(FLAIR)));
}

/// whatever a line's badge data is (nameless, odd, its map not here, its pictures still loading), the badge area
/// is a letter, a picture slot or nothing: never brackets, never a glyph that is a blank
#[test]
fn missing_or_loading_badge_data_draws_no_empty_brackets() {
    for name in [
        "",
        " ",
        "(",
        ")",
        "()",
        "[]",
        "-",
        "_",
        "subscriber",
        "badge",
        "member",
        "verified",
    ] {
        for ver in [0u16, 1, 3, u16::MAX] {
            let Some(bd) = Badge::from_name(name, ver) else {
                continue;
            };
            let g = bd.glyph();
            assert!(
                !g.is_whitespace() && !"()[]{}".contains(g),
                "{name:?}/{ver}: {g:?}"
            );
        }
    }
    let waiting = store(&[]);
    for platform in [Platform::Kick, Platform::Twitch, Platform::Youtube] {
        for have_map in [false, true] {
            let f = fixture(platform, have_map.then(kick_map));
            for badges in [
                Vec::new(),
                vec![badge("subscriber", 0)],
                vec![
                    badge("subscriber", 3),
                    badge("subscriber", 3),
                    badge("vip", 1),
                ],
                vec![badge("verified", 1), badge("member", 1)],
            ] {
                let m = msg(platform, badges.clone());
                for pictures in [false, true] {
                    let rows = lay_out(&f, &m, EmoteMode::Term(&waiting), pictures);
                    let text: String = rows[0]
                        .line
                        .spans
                        .iter()
                        .map(|s| s.content.as_ref())
                        .collect();
                    let head = &text[..text.find('u').unwrap_or(text.len())];
                    for bad in ["()", "( )", "[]", "[ ]", "{}"] {
                        assert!(!head.contains(bad), "{platform:?} {badges:?}: {head:?}");
                    }
                }
            }
        }
    }
}

/// ennortix's red mention row, 12-29: a line shown in a tab that is not its room's (the mentions tab has no room at all)
/// wore the letters S G H where the same line in its own room had pictures. its badges are its own room's
#[test]
fn a_line_from_another_room_wears_its_own_rooms_pictures_not_letters() {
    let mut pics = BadgePics::new(true);
    pics.seed(Platform::Twitch, "ennortix_room", twitch_map());
    let sub = vec![badge("subscriber", 12)];
    let mut m = msg(Platform::Twitch, sub);
    let at = |pics: &BadgePics, ch: &Channel, m: &Message| {
        slots(Some((pics, ch)), m, None, None, true)
            .iter()
            .map(|s| s.url().map(str::to_string))
            .collect::<Vec<_>>()
    };
    let mentions = Channel::special(heatsync_core::TabKind::Mentions, 10);
    let other = Channel::new("some_other_room", Platform::Twitch, 10);
    // no room on the line (an old one): the tab's own room, or none
    assert_eq!(at(&pics, &mentions, &m), [None], "no room, no picture");
    // the line says where it came from: its room's picture, in any tab
    m.extra.channel = "ennortix_room".into();
    assert_eq!(at(&pics, &mentions, &m), [Some(SUB12.to_string())]);
    assert_eq!(at(&pics, &other, &m), [Some(SUB12.to_string())]);
    // a room name no url may carry is not trusted: the tab's room again
    m.extra.channel = "../x".into();
    assert_eq!(at(&pics, &mentions, &m), [None]);
}

#[test]
fn a_streamers_ffz_art_stands_in_for_mod_and_vip_and_nothing_else() {
    let mut m = twitch_map();
    m.ffz_room(&json!({
        "mod_urls": {"1": "https://cdn.frankerfacez.com/room-badge/mod/id/1/v/a/1",
                     "2": "https://cdn.frankerfacez.com/room-badge/mod/id/1/v/a/2"},
        "vip_badge": {"1": "//cdn.frankerfacez.com/room-badge/vip/id/1/v/b/1"},
    }));
    let url = |n, v| m.url(Platform::Twitch, &badge(n, v));
    // 2x first; a leading // is https
    assert_eq!(
        url("moderator", 1),
        Some("https://cdn.frankerfacez.com/room-badge/mod/id/1/v/a/2")
    );
    assert_eq!(
        url("vip", 1),
        Some("https://cdn.frankerfacez.com/room-badge/vip/id/1/v/b/1")
    );
    // the rest of twitch's map is untouched
    assert_eq!(url("subscriber", 12), Some(SUB12));
}

#[test]
fn ffz_art_falls_back_to_the_old_mod_field_and_drops_hostile_or_empty_answers() {
    let mut m = twitch_map();
    m.ffz_room(&json!({"mod_urls": null, "moderator_badge": "https://cdn.frankerfacez.com/room-badge/mod/id/1/v/a/1"}));
    assert!(m
        .url(Platform::Twitch, &badge("moderator", 1))
        .unwrap()
        .ends_with("/1"));
    let mut h = twitch_map();
    h.ffz_room(&json!({"mod_urls": {"2": "https://evil.example/x"}, "vip_badge": {"1": 7}}));
    // off the ffz room cdn: twitch's own mod picture stays, vip stays a letter
    assert_eq!(h.url(Platform::Twitch, &badge("moderator", 1)), Some(MOD));
    assert_eq!(h.url(Platform::Twitch, &badge("vip", 1)), None);
    let mut n = twitch_map();
    n.ffz_room(&json!({"mod_urls": null, "vip_badge": null, "moderator_badge": null}));
    assert_eq!(n, twitch_map());
    n.ffz_room(&json!(3));
    assert_eq!(n, twitch_map());
}

#[test]
fn only_a_route_shaped_login_asks_ffz() {
    assert!(valid_ffz_login("nl_kripp"));
    assert!(!valid_ffz_login(""));
    assert!(!valid_ffz_login("a-b"));
    assert!(!valid_ffz_login(&"a".repeat(26)));
}

const YT_MEMBER: &str = "https://yt3.ggpht.com/y6T5j78TaX1dEPk=s32-c-k";

/// a youtube member's badge is the picture its own line came with (the channel's member art), kept per room;
/// only youtube's own picture hosts are believed, so a relayed line cannot make the terminal fetch anywhere else
#[test]
fn a_youtube_member_wears_the_art_its_line_came_with_and_only_from_youtubes_hosts() {
    let mut pics = BadgePics::new(true);
    let member = badge("member", 1);
    assert!(can_pic(Platform::Youtube, &member));
    assert!(!can_pic(Platform::Youtube, &badge("moderator", 1)));
    assert_eq!(pics.pic(Platform::Youtube, "vid1", &member), Pic::Never);
    for bad in [
        "https://evil.example/m.png",
        "http://yt3.ggpht.com/m",
        "https://yt3.ggpht.com.evil.example/m",
        "https://yt3.ggpht.com@evil.example/m",
        "https://yt3.ggpht.com/m n",
        "",
    ] {
        pics.learn_member("vid1", bad);
        assert_eq!(
            pics.pic(Platform::Youtube, "vid1", &member),
            Pic::Never,
            "{bad:?}"
        );
    }
    pics.learn_member("vid1", YT_MEMBER);
    assert_eq!(
        pics.pic(Platform::Youtube, "vid1", &member),
        Pic::At(YT_MEMBER)
    );
    assert_eq!(
        pics.pic(Platform::Youtube, "VID1", &member),
        Pic::At(YT_MEMBER)
    );
    assert_eq!(pics.pic(Platform::Youtube, "other", &member), Pic::Never);
    // letters mode never learns anything
    let mut off = BadgePics::new(false);
    off.learn_member("vid1", YT_MEMBER);
    assert_eq!(off.pic(Platform::Youtube, "vid1", &member), Pic::Never);
}

/// the learned art is what is drawn: a member's slot holds a picture with the channel's own address
#[test]
fn a_youtube_members_badge_is_drawn_as_its_picture() {
    let mut f = fixture(Platform::Youtube, None);
    f.pics.learn_member("room", YT_MEMBER);
    let s = store(&[YT_MEMBER]);
    let rows = lay_out(
        &f,
        &msg(Platform::Youtube, vec![badge("member", 1)]),
        EmoteMode::Term(&s),
        true,
    );
    assert_eq!(rows[0].places.len(), 1);
    assert!(rows[0].places[0].key.starts_with(YT_MEMBER));
}

const FFZ_SUPPORTER: &str = "https://cdn.frankerfacez.com/badge/3/2?tile=755000";

// knut's went-live line (the yellow one): no id of its own, the look that named the streamer found 5. his ffz
// supporter badge draws between the logo and the name, on ffz's brown tile, as it does in the extension and desktop
#[test]
fn a_went_live_row_wears_its_streamers_ffz_badge_between_the_logo_and_the_name() {
    use heatsync_core::{Note, NoteKind};
    let mut f = fixture(Platform::Twitch, Some(twitch_map()));
    f.pics
        .extra
        .seed_ffz(&json!({"badges": [{"id": 3, "color": "#755000",
        "urls": {"2": "//cdn.frankerfacez.com/badge/3/2"}}], "users": {"3": [5]}}));
    let mut m = msg(Platform::Twitch, Vec::new());
    m.user = "knut".into();
    m.uid = None;
    m.note = Some(Note {
        kind: NoteKind::Live,
        what: "went live — Gym and finishing PC build".into(),
    });
    let mut s = store(&[FFZ_SUPPORTER]);
    s.test_ready(
        &crate::emote::render::mark_key(crate::emote::logo::url_on_black(Platform::Twitch)),
        2,
        &[100],
    );
    let lay = |uid: Option<u64>| {
        let user = crate::paints::UserLook {
            uid,
            ..Default::default()
        };
        let look = Look {
            tag_platform: true,
            badges: Some(BadgeView {
                pics: &f.pics,
                ch: &f.ch,
                held: false,
            }),
            user: Some(&user),
            ..Look::default()
        };
        layout_message(&m, EmoteSet::none(), EmoteMode::Term(&s), 60, &look)
    };
    let rows = lay(Some(5));
    let keys: Vec<&str> = rows[0].places.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            crate::emote::render::mark_key(crate::emote::logo::url_on_black(Platform::Twitch)),
            badge_key(FFZ_SUPPORTER)
        ],
        "the logo on black, then his badge: {:?}",
        text_of(&rows)
    );
    assert!(rows[0].places[0].col < rows[0].places[1].col);
    assert!(text_of(&rows).contains("knut"), "{:?}", text_of(&rows));
    // a streamer nobody knows the id of has no badge to show
    assert_eq!(lay(None)[0].places.len(), 1);
}
