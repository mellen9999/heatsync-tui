use super::*;
use crate::http::LiveStatus;
use heatsync_core::proto::{parse, Event};

/// a name starting with `on` is live, on either platform.
fn fake(tw: &[String], kk: &[String]) -> Option<LiveStatus> {
    let on = |v: &[String]| v.iter().filter(|n| n.starts_with("on")).cloned().collect();
    Some(LiveStatus {
        live: on(tw),
        kick_live: on(kk),
        ..LiveStatus::default()
    })
}

fn down(_: &[String], _: &[String]) -> Option<LiveStatus> {
    None
}

/// `fake`, held until the test opens the gate: a round stays in flight for as long as the test needs it to.
static GATE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
static BELL: std::sync::Condvar = std::sync::Condvar::new();
fn held(tw: &[String], kk: &[String]) -> Option<LiveStatus> {
    let mut open = GATE.lock().unwrap();
    while !*open {
        open = BELL.wait(open).unwrap();
    }
    drop(open);
    fake(tw, kk)
}

fn tabs() -> Vec<Channel> {
    let mut merged = Channel::new("quiet2", Platform::Twitch, 5);
    merged.extra.push((Platform::Kick, "onkick".into()));
    vec![
        Channel::new("OnAir", Platform::Twitch, 5),
        Channel::new("quiet", Platform::Twitch, 5),
        merged,
        Channel::new("@onyt", Platform::Youtube, 5),
    ]
}

/// tick until the round in flight lands (a thread of its own answers it).
fn landed(
    t: &mut LiveTabs,
    ch: &[Channel],
    at: Instant,
    ask: fn(&[String], &[String]) -> Option<LiveStatus>,
) {
    let end = Instant::now() + Duration::from_secs(5);
    t.tick_with(ch, at, ask);
    while t.inflight && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
        t.tick_with(ch, at, ask);
    }
    assert!(!t.inflight, "the answer landed");
}

#[test]
fn the_open_twitch_and_kick_channels_are_asked_and_a_live_one_marks_its_tab() {
    let ch = tabs();
    assert_eq!(
        open(&ch),
        (
            vec!["onair".to_string(), "quiet".into(), "quiet2".into()],
            vec!["onkick".to_string()]
        ),
        "every leg, lowercase, never youtube"
    );
    let mut t = LiveTabs::default();
    landed(&mut t, &ch, Instant::now(), fake);
    assert!(t.has(&ch[0]));
    assert!(!t.has(&ch[1]));
    assert!(
        t.has(&ch[2]),
        "a merged tab is live when one of its legs is"
    );
    assert!(!t.has(&ch[3]), "youtube is never asked");
}

#[test]
fn a_failed_answer_keeps_the_marks_and_a_closed_tab_loses_its_own() {
    let mut ch = tabs();
    let t0 = Instant::now();
    let mut t = LiveTabs::default();
    landed(&mut t, &ch, t0, fake);
    landed(&mut t, &ch, t0 + EVERY, down);
    assert!(t.has(&ch[0]) && t.has(&ch[2]), "no answer is no news");
    ch.remove(0);
    assert!(t.tick_with(&ch, t0 + EVERY, down), "a mark went");
    ch.insert(0, Channel::new("onair", Platform::Twitch, 5));
    assert!(!t.has(&ch[0]), "a tab opened again waits for its answer");
}

#[test]
fn it_asks_every_ninety_seconds_and_soon_after_a_tab_opens_never_two_at_once() {
    let mut ch = tabs();
    let t0 = Instant::now();
    let mut t = LiveTabs::default();
    landed(&mut t, &ch, t0, fake);
    t.tick_with(&ch, t0 + EVERY - Duration::from_secs(1), fake);
    assert!(!t.inflight, "not due yet");
    ch.push(Channel::new("onnew", Platform::Twitch, 5));
    t.tick_with(&ch, t0 + Duration::from_secs(1), fake);
    assert!(!t.inflight, "a new tab waits out the short gap");
    // the round is held in flight, so the next tick finds it still out however fast its thread is
    t.tick_with(&ch, t0 + SOON, held);
    assert!(t.inflight, "then it is asked");
    let asked = t.asked.as_ref().map(|a| a.0);
    t.tick_with(&ch, t0 + SOON + EVERY, fake);
    assert_eq!(t.asked.as_ref().map(|a| a.0), asked, "one round at a time");
    *GATE.lock().unwrap() = true;
    BELL.notify_all();
    landed(&mut t, &ch, t0 + SOON, fake);
    assert!(t.has(ch.last().unwrap()));
}

#[test]
fn the_demo_asks_nothing_and_shows_its_live_room() {
    let ch = heatsync_core::mock::channels();
    let mut t = LiveTabs::seeded(&heatsync_core::mock::live());
    t.tick_with(&ch, Instant::now(), fake);
    assert!(!t.inflight && t.asked.is_none(), "nothing asked");
    assert!(t.has(&ch[0]) && !t.has(&ch[1]));
}

#[test]
fn a_go_live_from_the_socket_marks_the_tab_at_once_and_a_sign_off_clears_it() {
    let line = |raw: &str| match parse(raw) {
        Event::Chat(l) => l,
        e => panic!("{e:?}"),
    };
    let mut app = crate::special::tests::app();
    let x_7 = app.channels[0].clone();
    crate::feed::route(
        &mut app,
        line(r#"{"type":"stream:online","platform":"twitch","channel":"x_7","game":"Doom"}"#),
        0,
    );
    assert!(app.live_tabs.has(&x_7));
    crate::feed::route(
        &mut app,
        line(r#"{"type":"stream:offline","platform":"twitch","channel":"x_7"}"#),
        1,
    );
    assert!(!app.live_tabs.has(&x_7));
}

#[test]
fn the_tab_bar_draws_the_mark_after_a_live_tab_only() {
    let mut app = crate::special::tests::app();
    app.live_tabs.mark(Platform::Kick, "ex_p5", true);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 1)).unwrap();
    term.draw(|f| crate::draw::draw_tabs(f, f.area(), &app))
        .unwrap();
    let row: String = (0..60)
        .map(|x| term.backend().buffer()[(x, 0)].symbol().to_string())
        .collect();
    let (x_7, ex_p5) = (row.find("x_7").unwrap(), row.find("ex_p5").unwrap());
    let dot = row.find(crate::tablabel::LIVE).expect("a mark");
    assert!(dot > ex_p5 && ex_p5 > x_7, "{row}");
    assert_eq!(row.matches(crate::tablabel::LIVE).count(), 1, "{row}");
}

#[test]
fn watch_plays_the_live_leg_of_a_merged_tab_else_the_first() {
    let ch = tabs();
    let mut t = LiveTabs::seeded(&[(Platform::Kick, "onkick".into())]);
    // the merged tab's kick leg is the live one, though twitch is its first
    assert_eq!(t.watch_leg(&ch[2]), Some((Platform::Kick, "onkick")));
    // nothing live in a tab, or no dot at all (youtube): the first leg
    assert_eq!(t.watch_leg(&ch[1]), Some((Platform::Twitch, "quiet")));
    assert_eq!(t.watch_leg(&ch[3]), Some((Platform::Youtube, "@onyt")));
    // it goes off air: back to the first leg
    t.mark(Platform::Kick, "onkick", false);
    assert_eq!(t.watch_leg(&ch[2]), Some((Platform::Twitch, "quiet2")));
    // a tab that is no channel has nothing to play
    let mut feed = Channel::new("feed", Platform::Twitch, 5);
    feed.kind = TabKind::Feed;
    assert_eq!(t.watch_leg(&feed), None);
}

#[test]
fn a_youtube_tab_is_live_while_its_feed_says_so_and_a_round_never_wipes_it() {
    let ch = tabs();
    let mut t = LiveTabs::default();
    assert!(!t.has(&ch[3]));
    assert!(
        t.mark(Platform::Youtube, "@OnYt", true),
        "the socket's word, any case"
    );
    assert!(t.has(&ch[3]));
    // the ask for twitch and kick comes back and the keep pass runs: the youtube mark stays
    landed(&mut t, &ch, Instant::now(), fake);
    assert!(t.has(&ch[3]), "a round of asks is not the feed's word");
    assert!(t.mark(Platform::Youtube, "@onyt", false));
    assert!(!t.has(&ch[3]));
    // a tab that is closed takes its mark with it
    t.mark(Platform::Youtube, "@onyt", true);
    let gone = &ch[..3];
    assert!(t.tick_with(gone, Instant::now(), down));
    assert!(!t.has(&ch[3]));
}
