//! a room's pictures, from the start to every one drawn, on a clock: fifty distinct emotes asked for at once off a
//! cdn that serves each file 150ms late (the real round trip to 7tv's from the us west coast is about that),
//! through the real loader threads and the loop's own cadence. what it shows is where the time goes that is ours
//! (how many fetch side by side, whether a finished picture waits for the next 200ms tick to be drawn, whether
//! a start fetches again what the last start had) and what is not (the round trips themselves, and the time the
//! terminal takes to swallow the pictures, which only a real terminal can say).
//!
//! `load_table` (ignored) prints it: `cargo test --release -p heatsync-tui load_table -- --ignored --nocapture`.
//! the fetch is the seam of `mockimg::served_late` (a palette square, `LATE_MS` late); decode and encode here
//! are of a one-frame picture, so what the test measures is the waiting; `stage_costs` (in `emote::render`)
//! is the cost of a real animated emote.

use crate::app::{App, Feed, InputMode};
use crate::emote::render::EmoteStore;
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::{Channel, Platform};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// pictures in the room
const PICS: usize = 50;
/// the cdn serves a picture this late
const FETCH_LATE: u64 = 150;
/// the loop's data tick
const TICK: Duration = Duration::from_millis(200);

/// the address of picture `i`: one 7tv emote id, so it is the kind of address that can be kept
fn url(i: usize) -> String {
    format!("https://cdn.7tv.app/emote/{i:026}/1x.webp")
}

fn emote(i: usize) -> Emote {
    let mut e =
        heatsync_core::emote::msg_ref(&format!("Pic{i:02}"), &url(i), "7tv", false).unwrap();
    e.id = format!("{i}");
    e
}

/// a live twitch tab (normal mode, chat on screen) whose room holds `PICS` emotes, each said in one line
fn room(loaders: usize) -> App {
    let mut app = crate::special::tests::app();
    app.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    app.channels = vec![Channel::new("xqc", Platform::Twitch, 200)];
    app.emotes = vec![EmoteSet::from_list((0..PICS).map(emote)).into()];
    for i in 0..PICS {
        let mut m = crate::sendmark::stand_in(
            Platform::Twitch,
            "xqc",
            &format!("ann{}", i % 7),
            &format!("Pic{i:02}"),
            i as u64 + 1,
        );
        m.extra.send = None;
        m.extra.mine = false;
        app.channels[0].record(m, i as u64 + 1);
    }
    app.store = Some(EmoteStore::test_live_n(8, 16, loaders));
    app.focus = 0;
    app.mode = InputMode::Normal;
    app
}

/// when each of the room's pictures was ready, and when the first frame that shows all of them was drawn, in ms
/// from the start. the loop is `main::run`'s for what loads: the same wake, the tick, the wait
fn start(loaders: usize) -> (f64, f64) {
    let mut app = room(loaders);
    let mut term = Terminal::new(TestBackend::new(120, 60)).unwrap();
    crate::mockimg::LATE_MS.store(FETCH_LATE, Ordering::Relaxed);
    let t0 = Instant::now();
    // every line of the room asks for its picture as it lands
    let text = (0..PICS)
        .map(|i| format!("Pic{i:02}"))
        .collect::<Vec<_>>()
        .join(" ");
    {
        let App {
            store, fb, emotes, ..
        } = &mut app;
        crate::feed::request_stacks(
            store,
            fb,
            &emotes[0],
            &emotes[0],
            &text,
            false,
            Default::default(),
        );
    }
    let keys: Vec<String> = (0..PICS).map(url).collect();
    let all_ready = |app: &App| {
        keys.iter()
            .all(|k| app.store.as_ref().unwrap().cells(k).is_some())
    };
    let (mut built, mut last_tick, mut woke) = (None, Instant::now(), true);
    loop {
        let mut dirty = woke;
        woke = false;
        let (loaded, changed) = crate::tabwarm::wake(&mut app);
        dirty |= crate::tabwarm::redraw(changed, loaded);
        if built.is_none() && all_ready(&app) {
            built = Some(t0.elapsed().as_secs_f64() * 1e3);
        }
        if dirty {
            term.draw(|f| crate::draw::ui(f, &app))
                .expect("a test frame");
            if all_ready(&app) {
                crate::mockimg::LATE_MS.store(0, Ordering::Relaxed);
                return (
                    built.expect("built before drawn"),
                    t0.elapsed().as_secs_f64() * 1e3,
                );
            }
        }
        std::thread::sleep(crate::tabwarm::poll_wait(&app));
        if last_tick.elapsed() >= TICK {
            last_tick = Instant::now();
            woke = true;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(60),
            "the room never loaded"
        );
    }
}

/// median of `n` starts: (every picture built, every picture drawn)
fn median(loaders: usize, n: usize) -> (f64, f64) {
    let mut v: Vec<(f64, f64)> = (0..n).map(|_| start(loaders)).collect();
    v.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
    v[v.len() / 2]
}

#[test]
#[ignore]
fn load_table() {
    let _clock = crate::mockimg::CLOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    // no folder for the disk cache: every start fetches everything, as the app did before it had one
    for loaders in [8, 16] {
        let (built, drawn) = median(loaders, 5);
        println!(
            "{PICS} pictures at {FETCH_LATE}ms, {loaders:>2} fetchers, no disk cache: all built {built:>5.0}ms, all drawn {drawn:>5.0}ms"
        );
    }
    // a folder: the first start fills it, the second finds every picture in it
    let dir = std::env::temp_dir().join(format!("hs-loadtime-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    *crate::imgcache::TEST_DIR.lock().unwrap() = Some(dir.clone());
    let (built, drawn) = start(crate::emote::render::LOADERS);
    println!("   first start, disk cache empty:        all built {built:>5.0}ms, all drawn {drawn:>5.0}ms");
    let (built, drawn) = median(crate::emote::render::LOADERS, 5);
    println!("   next start, every picture on disk:    all built {built:>5.0}ms, all drawn {drawn:>5.0}ms");
    *crate::imgcache::TEST_DIR.lock().unwrap() = None;
    let _ = std::fs::remove_dir_all(&dir);
}

// the same on a clock, held to a ceiling: ignored with the table (a wall clock on a shared box is a reading of the
// box, as `latency_tests` says). what is held without a clock is `a_picture_fetched_once_is_read_from_disk_after`
#[test]
#[ignore]
fn a_room_found_on_disk_is_drawn_in_one_pass_and_a_new_one_as_it_loads() {
    let _clock = crate::mockimg::CLOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("hs-loadtime-plain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    *crate::imgcache::TEST_DIR.lock().unwrap() = Some(dir.clone());
    let (_, cold) = start(crate::emote::render::LOADERS);
    let (_, warm) = start(crate::emote::render::LOADERS);
    *crate::imgcache::TEST_DIR.lock().unwrap() = None;
    let _ = std::fs::remove_dir_all(&dir);
    println!("{PICS} pictures: cold {cold:.0}ms, from disk {warm:.0}ms");
    // 50 pictures over 16 fetchers is four round trips of 150ms; a tick of 200ms on top is what the old loop added
    assert!(cold < 800.0, "a cold room took {cold:.0}ms");
    assert!(warm < 150.0, "a room on disk took {warm:.0}ms");
}

#[test]
fn a_picture_fetched_once_is_read_from_disk_after() {
    let _clock = crate::mockimg::CLOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("hs-loadtime-disk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    *crate::imgcache::TEST_DIR.lock().unwrap() = Some(dir.clone());
    let u = url(7);
    // the first time it comes off the (test) network and is kept
    crate::mockimg::LATE_MS.store(1, Ordering::Relaxed);
    let first = crate::http::image_bytes(&u).expect("served");
    // with the network gone it is still there: the second start does not fetch it
    crate::mockimg::LATE_MS.store(0, Ordering::Relaxed);
    let second = crate::http::image_bytes(&u);
    // a picture whose address does not name it by its id is never kept
    crate::mockimg::LATE_MS.store(1, Ordering::Relaxed);
    let badge = "https://heatsync.org/badges/kick/mod.png";
    let _ = crate::http::image_bytes(badge).expect("served");
    crate::mockimg::LATE_MS.store(0, Ordering::Relaxed);
    let kept_badge = crate::imgcache::get(badge);
    *crate::imgcache::TEST_DIR.lock().unwrap() = None;
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(second.as_deref(), Some(&first[..]));
    assert_eq!(kept_badge, None);
}
