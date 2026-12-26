use super::*;
use serde_json::json;

const START: i64 = 1_798_000_200_000;

fn vod() -> Vod {
    Vod {
        id: "1".into(),
        channel: "f_one1".into(),
        start: START,
        duration: 3_600_000,
        broadcast: true,
    }
}

fn wire(t: i64, text: &str) -> Value {
    json!([
        t,
        "bob",
        "Bob",
        "#ff0000",
        [],
        text,
        null,
        null,
        1,
        format!("id{t}")
    ])
}

fn bucket(lines: Vec<Value>) -> Option<Bucket> {
    let v = json!({"v": 1, "lines": lines, "events": [], "saved": {"day": true}});
    parse_bucket(&v, "f_one1", START)
}

fn words(m: &[Message]) -> Vec<&str> {
    m.iter().map(|m| m.text.as_str()).collect()
}

#[test]
fn a_vod_is_named_by_id_or_link() {
    assert_eq!(vod_ref("v123"), Some(("123".into(), None)));
    assert_eq!(
        vod_ref("https://www.twitch.tv/videos/123?t=1h2m3s"),
        Some(("123".into(), Some(3723)))
    );
    for bad in [
        "",
        "abc",
        "https://evil.example/videos/1",
        "twitch.tv/f_one1",
    ] {
        assert_eq!(vod_ref(bad), None, "{bad}");
    }
    assert_eq!(offset("1:02:03"), Some(3723));
    assert_eq!(offset("3s1h"), None);
    assert_eq!(clock_text(3_723_000), "1:02:03");
}

#[test]
fn the_vod_answer_is_checked() {
    let v = json!({"channel_login": "F_one1", "created_at": "2026-12-22T10:00:00Z", "duration_seconds": 90});
    let got = parse_vod(&v, "5").expect("a vod");
    assert_eq!((got.channel.as_str(), got.duration), ("f_one1", 90_000));
    let bad = json!({"channel_login": "a/b", "created_at": "2026-12-22T10:00:00Z"});
    assert_eq!(parse_vod(&bad, "5"), None);
}

#[test]
fn lines_and_events_wear_the_vod_time() {
    let v = json!({"v": 1, "saved": {"day": true},
        "lines": [wire(START + 61_000, "\u{1}ACTION waves\u{1}"), json!([1])],
        "events": [[START + 1000, "redeem", "al", "Al", "hydrate", null, 500]]});
    let b = parse_bucket(&v, "f_one1", START).expect("a bucket");
    assert_eq!(b.lines.len(), 2);
    let note = b.lines[0].msg.note.as_ref().expect("an event");
    assert_eq!(note.what, "Al redeemed hydrate (500)");
    let m = &b.lines[1].msg;
    assert_eq!(
        (m.text.as_str(), m.tags[0].text.as_str()),
        ("waves", "1:01")
    );
    assert!(m.extra.action && m.extra.first);
    assert!(bucket_path("f_one1", bucket_start(START)).ends_with('Z'));
}

#[test]
fn an_unreadable_bucket_is_not_an_empty_one() {
    let v = json!({"v": 1, "unavailable": true, "lines": []});
    assert!(parse_bucket(&v, "a", 0).is_none());
    assert!(parse_bucket(&Value::Null, "a", 0).is_none());
}

#[test]
fn a_jump_shows_what_came_before_and_play_adds_what_is_crossed() {
    let b0 = bucket_start(START);
    let mut r = Replay::new(vod(), 10, 0);
    assert_eq!(r.tick(0).ask, [b0]);
    assert!(r.tick(0).ask.is_empty());
    r.landed(
        b0,
        bucket(vec![wire(START + 1000, "a"), wire(START + 10_500, "b")]),
        0,
    );
    let step = r.tick(0);
    assert!(step.reset);
    assert_eq!(words(&step.lines), ["a"]);
    let step = r.tick(1000);
    assert!(!step.reset);
    assert_eq!(words(&step.lines), ["b"]);
    r.seek_to(5000, 2000);
    assert_eq!(words(&r.tick(2000).lines), ["a"]);
}

#[test]
fn the_clock_pauses_and_changes_speed_and_a_failed_bucket_waits() {
    let mut r = Replay::new(vod(), 10, 0);
    r.toggle(1000);
    assert_eq!(r.pos(9000), 11_000);
    r.toggle(9000);
    r.speed_by(2, 9000);
    assert_eq!(r.pos(10_000), 15_000);
    r.seek_to(i64::MAX, 10_000);
    assert_eq!(r.pos(20_000), 3_600_000);

    let b0 = bucket_start(START);
    let mut r = Replay::new(vod(), 0, 0);
    r.tick(0);
    r.landed(b0, None, 0);
    assert_eq!(r.gap(0), Some(Gap::Unread));
    assert!(r.tick(2000).ask.is_empty());
    assert_eq!(r.tick(4000).ask, [b0]);
}
