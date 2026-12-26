use super::*;

fn t0() -> Instant {
    Instant::now()
}

#[test]
fn a_status_shows_once_and_again_only_when_it_changes() {
    let (mut y, now) = (YtLive::default(), t0());
    assert!(y.note("@me_own", "", "not-live", now));
    assert!(
        !y.note("@Me_own", "", "not-live", now),
        "same status, any case"
    );
    assert!(y.note("@me_own", "vid12345678", "connected", now));
    assert!(y.note("@me_own", "", "ended", now));
}

#[test]
fn a_video_id_tab_is_its_own_video_and_is_never_tracked() {
    let (mut y, now) = (YtLive::default(), t0());
    assert!(y.note("4tDC0sKhTnA", "4tDC0sKhTnA", "connected", now));
    assert!(y.by.is_empty());
    assert_eq!(y.video("4tDC0sKhTnA"), Some("4tDC0sKhTnA"));
    assert_eq!(y.leave("4tDC0sKhTnA").as_deref(), Some("4tDC0sKhTnA"));
}

#[test]
fn a_handle_knows_its_video_only_while_connected() {
    let (mut y, now) = (YtLive::default(), t0());
    assert_eq!(y.video("@me_own"), None);
    y.note("@me_own", "vid12345678", "connected", now);
    assert_eq!(y.video("@ME_OWN"), Some("vid12345678"));
    y.note("@me_own", "vid12345678", "ended", now);
    assert_eq!(
        y.video("@me_own"),
        None,
        "an ended stream is nobody to send to"
    );
}

#[test]
fn leaving_names_the_video_to_stop_and_forgets_the_tab() {
    let (mut y, now) = (YtLive::default(), t0());
    y.note("@me_own", "vid12345678", "connected", now);
    assert_eq!(y.leave("@me_own").as_deref(), Some("vid12345678"));
    assert_eq!(y.leave("@me_own"), None);
    y.note("@off", "", "not-live", now);
    assert_eq!(y.leave("@off"), None, "nothing was streaming to stop");
}

#[test]
fn a_tab_that_is_not_live_is_asked_again_after_the_wait_one_at_a_time_and_a_live_one_never() {
    let (mut y, now) = (YtLive::default(), t0());
    y.note("@off", "", "not-live", now);
    y.note("@on", "vid12345678", "connected", now);
    y.note("@full", "", "no-slot", now);
    let open = ["@off", "@on", "@full", "plainvideo1"];
    assert_eq!(y.due(&open, now + Duration::from_secs(89)), None);
    assert_eq!(y.due(&open, now + RETRY).as_deref(), Some("@off"));
    assert_eq!(
        y.due(&open, now + RETRY + Duration::from_secs(5)),
        None,
        "one ask per gap, across tabs"
    );
    assert_eq!(y.due(&open, now + RETRY + GAP).as_deref(), Some("@full"));
    assert_eq!(
        y.due(&open, now + RETRY + GAP * 2),
        None,
        "asked once, then waits again"
    );
    y.note("@on", "", "ended", now + RETRY + GAP * 2);
    assert_eq!(
        y.due(&open, now + RETRY * 2 + GAP * 3).as_deref(),
        Some("@off")
    );
}

#[test]
fn ten_misses_slow_a_tab_to_every_five_minutes_and_a_stream_resets_it() {
    let (mut y, mut now) = (YtLive::default(), t0());
    y.note("@off", "", "not-live", now);
    for _ in 0..GIVE_UP_AFTER {
        now += RETRY;
        assert_eq!(y.due(&["@off"], now).as_deref(), Some("@off"));
        y.note("@off", "", "not-live", now); // the answer: still not live
    }
    now += RETRY + GAP;
    assert_eq!(
        y.due(&["@off"], now),
        None,
        "past ten misses 90s is too soon"
    );
    now += SLOW;
    assert_eq!(y.due(&["@off"], now).as_deref(), Some("@off"));
    y.note("@off", "vid12345678", "connected", now);
    y.note("@off", "", "ended", now);
    now += RETRY + GAP;
    assert_eq!(
        y.due(&["@off"], now).as_deref(),
        Some("@off"),
        "a stream started again: back to the quick ask"
    );
}

#[test]
fn a_tab_that_closed_is_not_asked_for() {
    let (mut y, now) = (YtLive::default(), t0());
    y.note("@off", "", "not-live", now);
    assert_eq!(y.due(&[], now + RETRY), None);
}

#[test]
fn a_waiting_room_is_a_chat_the_tab_is_in_and_is_not_asked_again() {
    let (mut y, now) = (YtLive::default(), t0());
    // youtube's scheduled broadcast: chat open, not started. a send names its video, and the tab is
    // not "waiting for a stream": connected comes by itself when the show starts
    assert!(y.note("@me_own", "vid12345678", "upcoming", now));
    assert_eq!(y.video("@me_own"), Some("vid12345678"));
    assert_eq!(y.due(&["@me_own"], now + SLOW * 2), None);
    assert!(
        y.note("@me_own", "vid12345678", "connected", now),
        "the start is a change"
    );
    assert_eq!(y.video("@me_own"), Some("vid12345678"));
}

#[test]
fn an_offline_spell_says_each_thing_once_whatever_comes_between() {
    let (mut y, now) = (YtLive::default(), t0());
    assert!(y.note("@off", "", "not-live", now));
    assert!(y.note("@off", "", "error", now));
    assert!(!y.note("@off", "", "not-live", now));
    y.note("@off", "", "no-slot", now);
    assert!(!y.note("@off", "", "not-live", now));
    assert!(y.note("@off", "vid12345678", "upcoming", now));
    assert!(!y.note("@off", "vid12345678", "upcoming", now));
    assert!(y.note("@off", "", "not-live", now), "it was up in between");
}
