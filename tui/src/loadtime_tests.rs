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
        dirty |= crate::tabwarm::redraw(&app, changed, loaded);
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
    // the disk cache has no folder under test, so every start fetches everything, as the app did
    for loaders in [8, 16] {
        let (built, drawn) = median(loaders, 5);
        println!(
            "{PICS} pictures at {FETCH_LATE}ms, {loaders:>2} fetchers: all built {built:>5.0}ms, all drawn {drawn:>5.0}ms"
        );
    }
}
