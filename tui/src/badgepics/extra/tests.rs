use super::*;
use serde_json::json;

const SUB: &str = "https://static-cdn.jtvnw.net/badges/v1/abc/1";
const STV: &str = "https://cdn.7tv.app/badge/01ABC/2x.webp";
const CHAT: &str = "https://fourtf.com/chatterino/badges/supporter2x.png";

fn line(uid: &str) -> Message {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "bob", "hi", 1);
    m.uid = Some(uid.into());
    m
}

#[test]
fn a_flair_is_the_twitch_sub_badge_on_twitchs_cdn_and_nothing_else() {
    let v = json!({"flairs": {
        "1": {"flair_type": "twitch_sub", "badge_url": SUB, "tier": "1000"},
        "2": {"flair_type": "twitch_sub", "badge_url": "https://evil.example/x.png"},
        "3": {"flair_type": "something_else", "badge_url": SUB},
        "4": {"flair_type": "twitch_sub"},
        "9": {"flair_type": "twitch_sub", "badge_url": SUB}}});
    let got = parse_flairs(&v, &[1, 2, 3, 4, 5]).unwrap();
    assert_eq!(got[&1].as_deref(), Some(SUB));
    for id in [2, 3, 4, 5] {
        assert_eq!(got[&id], None, "{id}");
    }
    assert!(
        !got.contains_key(&9),
        "an id nobody asked about is not read"
    );
    // not the shape the route answers with: asked again later, never "wears none"
    for bad in [json!({}), json!({"flairs": []}), json!(3), json!(null)] {
        assert!(parse_flairs(&bad, &[1]).is_none(), "{bad}");
    }
    let long = format!("{TWITCH_CDN}{}", "a".repeat(MAX_URL));
    let v = json!({"flairs": {"1": {"flair_type": "twitch_sub", "badge_url": long}}});
    assert_eq!(parse_flairs(&v, &[1]).unwrap()[&1], None);
}

#[test]
fn the_chatterino_list_reads_its_own_art_for_each_person_and_is_bounded() {
    let v = json!({"badges": [
        {"tooltip": "a", "image1": "https://fourtf.com/chatterino/badges/dev.png",
         "image2": CHAT, "users": [1, "2", "x", -3, 4.5, null]},
        {"tooltip": "b", "image1": "https://chatterino.com/badges/h.png", "users": ["1"]},
        {"tooltip": "evil", "image1": "https://evil.example/x.png", "users": [7]},
        {"tooltip": "nopic", "users": [8]}]});
    let got = parse_chatterino(&v);
    assert_eq!(got[&1], [CHAT, "https://chatterino.com/badges/h.png"]);
    assert_eq!(got[&2], [CHAT]);
    assert!(!got.contains_key(&7) && !got.contains_key(&8));
    assert_eq!(got.len(), 2);
    assert!(parse_chatterino(&json!({"badges": 3})).is_empty());
    assert!(parse_chatterino(&json!(null)).is_empty());
    // a hostile list is capped
    let users: Vec<u64> = (0..LIST_USERS as u64 + 100).collect();
    let big = json!({"badges": [{"image1": CHAT, "users": users}]});
    assert_eq!(parse_chatterino(&big).len(), LIST_USERS);
}

#[test]
fn a_chatter_wears_the_7tv_badge_then_chatterinos_then_the_flair_at_most_three() {
    let mut x = Extras::new();
    x.seed_chatterino(&json!({"badges": [{"image2": CHAT, "users": [5]}]}));
    x.seed_flair(5, Some(SUB));
    let m = line("5");
    assert_eq!(x.urls(&m, Some(STV), None), [STV, CHAT, SUB]);
    assert_eq!(x.urls(&m, None, None), [CHAT, SUB]);
    // a 7tv address off 7tv's badge path is nothing
    assert_eq!(
        x.urls(&m, Some("https://evil.example/b.webp"), None),
        [CHAT, SUB]
    );
    assert_eq!(
        x.urls(
            &m,
            Some("https://cdn.7tv.app/badge/x/../../emote/y.webp"),
            None
        ),
        [CHAT, SUB]
    );
    // the three that never are: a chatter of another id, a kick line, and an id that is not a number
    assert!(x.urls(&line("6"), None, None).is_empty());
    let mut k = line("5");
    k.platform = Platform::Kick;
    assert_eq!(
        x.urls(&k, Some(STV), None),
        [STV],
        "chatterino and flair are twitch's"
    );
    assert_eq!(x.urls(&line("kick_5"), None, None), Vec::<&str>::new());
}

const FFZ_SUPPORTER: &str = "https://cdn.frankerfacez.com/badge/3/2?tile=755000";

fn ffz_list() -> serde_json::Value {
    json!({"badges": [
        {"id": 3, "title": "FFZ Supporter", "color": "#755000",
         "urls": {"1": "//cdn.frankerfacez.com/badge/3/1", "2": "//cdn.frankerfacez.com/badge/3/2"}},
        {"id": 4, "color": "#ff0000", "urls": {"1": "https://evil.example/x.png"}},
        {"id": 5, "urls": {"1": "https://cdn.frankerfacez.com/badge/5/1"}},
        {"id": 6, "color": "#00ff00", "urls": {"2": "https://cdn.frankerfacez.com/badge/6/../../x"}}],
     "users": {"3": [5, 9, "x", -1], "4": [5], "5": [9], "6": [5], "77": [5]}})
}

// knut's ffz supporter badge: the list reads to each twitch id the art ffz gives it, on the badge's own colour
#[test]
fn the_ffz_list_reads_its_2x_art_on_its_tile_colour_for_each_person_and_nothing_off_ffz() {
    let got = parse_ffz(&ffz_list()).unwrap();
    assert_eq!(got.of(5).collect::<Vec<_>>(), [FFZ_SUPPORTER]);
    assert_eq!(
        got.of(9).collect::<Vec<_>>(),
        [FFZ_SUPPORTER, "https://cdn.frankerfacez.com/badge/5/1"],
        "a badge with no colour has no tile; a person's kinds keep the list's order"
    );
    assert_eq!(got.of(1).count(), 0);
    // not the shape the route answers with: asked again later, nothing held
    for bad in [
        json!(null),
        json!({"badges": 3}),
        json!({"badges": [], "users": []}),
    ] {
        assert!(parse_ffz(&bad).is_none(), "{bad}");
    }
    // a hostile list is capped
    let users: Vec<u64> = (0..FFZ_USERS as u64 + 100).collect();
    let big = json!({"badges": [{"id": 1, "urls": {"1": "https://cdn.frankerfacez.com/badge/1/1"}}],
        "users": {"1": users}});
    assert_eq!(parse_ffz(&big).unwrap().wearers.len(), FFZ_USERS);
}

// a went-live row carries no id of its own: the id the look that named the streamer found draws the badge, after
// chatterino's and before the flair, and only while third-party badges are on
#[test]
fn a_chatters_ffz_badge_draws_on_a_line_with_no_id_of_its_own() {
    let mut x = Extras::new();
    x.seed_ffz(&ffz_list());
    x.seed_chatterino(&json!({"badges": [{"image2": CHAT, "users": [5]}]}));
    x.seed_flair(5, Some(SUB));
    let mut bare = line("5");
    bare.uid = None;
    assert_eq!(x.urls(&line("5"), None, None), [CHAT, FFZ_SUPPORTER, SUB]);
    assert_eq!(x.urls(&bare, None, Some(5)), [CHAT, FFZ_SUPPORTER, SUB]);
    assert!(x.urls(&bare, None, None).is_empty());
    let mut kick = bare.clone();
    kick.platform = Platform::Kick;
    assert!(
        x.urls(&kick, None, Some(5)).is_empty(),
        "an id is a twitch id"
    );
    x.set_third(false);
    assert_eq!(x.urls(&bare, None, Some(5)), [SUB]);
}

#[test]
fn each_switch_takes_away_only_its_own_pictures() {
    let mut x = Extras::new();
    x.seed_chatterino(&json!({"badges": [{"image2": CHAT, "users": [5]}]}));
    x.seed_flair(5, Some(SUB));
    let m = line("5");
    x.set_third(false);
    assert_eq!(x.urls(&m, None, None), [SUB]);
    x.set_third(true);
    x.set_flair(false);
    assert_eq!(x.urls(&m, None, None), [CHAT]);
    x.set_flair(true);
    // and with every one it may show, the cap is three
    let mut many = Extras::new();
    many.seed_chatterino(&json!({"badges": [
        {"image2": CHAT, "users": [5]},
        {"image1": "https://fourtf.com/a.png", "users": [5]},
        {"image1": "https://fourtf.com/b.png", "users": [5]}]}));
    many.seed_flair(5, Some(SUB));
    assert_eq!(many.urls(&m, Some(STV), None).len(), MAX_EXTRA);
}

#[test]
fn a_chatter_is_asked_for_once_and_only_when_it_is_on_screen_twitch_and_the_switch_is_on() {
    let mut x = Extras::new();
    let m = line("5");
    x.want(&m);
    x.want(&m);
    assert_eq!(x.wanted, [5], "once, however many lines");
    x.want(&line("kick_7"));
    let mut k = line("8");
    k.platform = Platform::Kick;
    x.want(&k);
    assert_eq!(x.wanted, [5]);
    // held fresh: not asked again
    x.seed_flair(6, None);
    x.want(&line("6"));
    assert_eq!(x.wanted, [5]);
    // switched off: never
    let mut off = Extras::new();
    off.set_flair(false);
    off.want(&m);
    assert!(off.wanted.is_empty());
}

#[test]
fn the_chatters_held_are_bounded() {
    let mut x = Extras::new();
    for i in 0..(MAX_CHATTERS as u64 + 50) {
        x.want(&line(&i.to_string()));
    }
    assert_eq!(
        x.flairs.len(),
        MAX_CHATTERS,
        "every slot in flight: no more are asked"
    );
    // answers land: the oldest makes room for a new chatter
    for e in x.flairs.values_mut() {
        e.asked = false;
    }
    x.want(&line("99999"));
    assert_eq!(x.flairs.len(), MAX_CHATTERS);
    assert!(x.flairs.contains_key(&99999));
}
