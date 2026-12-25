//! tab to picture, on a clock: a person types a word at a key every 90ms, presses tab 90ms after the last key, and
//! the box has to show the emote's picture, not its name. the pictures come off a cdn that serves every file 150ms
//! late, the emote search answers 90ms late, and both run on the real loader threads and the real loop's cadence.
//!
//! `Sim` is the app's loop in miniature: the same calls, in the same order and with the same waits as
//! `main::run`, for what typing and tab touch (a key, the loads, the answers, the draw). the clock is real: it
//! sleeps where the loop would block in `event::poll`.
//!
//! the plain test holds one run of each word to a bound that only a warm-before-tab loop can meet. `tab_table`
//! (ignored) runs each several times and prints the ms: `cargo test --release -p heatsync-tui tab_table --
//! --ignored --nocapture`.

use crate::app::{App, Feed, InputMode};
use crate::emote::render::EmoteStore;
use crate::input::handle_key;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::emote::{Emote, EmoteSet};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// a key every this long
const KEY_EVERY: Duration = Duration::from_millis(90);
/// tab this long after the last key
const TAB_AFTER: Duration = Duration::from_millis(90);
/// the cdn serves a picture this late
const FETCH_LATE: u64 = 150;
/// the emote search answers this late
const ASK_LATE: Duration = Duration::from_millis(90);
/// the loop's data tick
const TICK: Duration = Duration::from_millis(200);

fn room_emote(n: &str) -> Emote {
    let mut e =
        heatsync_core::emote::msg_ref(n, &format!("https://cdn/{n}.webp"), "7tv", false).unwrap();
    e.id = n.into();
    e
}

/// what the slow server holds: five names that contain `xyzzy`, and the one word it answers whole (a word of
/// three letters or more is not capped, so a longer one is cut from it)
fn server(q: &str) -> (Vec<Emote>, bool) {
    const NAMES: [&str; 6] = [
        "Xyzzy", "xyzzyBoo", "xyzzyHi", "xyzzyGG", "xyzzyLul", "Qxyzzy",
    ];
    let rows: Vec<Value> = NAMES
        .iter()
        .enumerate()
        .filter(|(_, n)| n.to_ascii_lowercase().contains(q))
        .map(|(i, n)| {
            json!({"name": n, "id": format!("01F6X47D7G0000374S98XE8M{i:02}"), "pop": 100 - i, "cw_cats": [], "nsfw": false})
        })
        .collect();
    let hits = heatsync_core::catalog::parse(&json!({"results": {"7tv": rows}}), q);
    (hits, q.len() >= 3)
}

/// the same server, but every word is its own ask: nothing is ever cut from a shorter word's answer
fn server_capped(q: &str) -> (Vec<Emote>, bool) {
    (server(q).0, false)
}

struct Sim {
    app: App,
    term: Terminal<TestBackend>,
    last_tick: Instant,
    woke: bool,
}

impl Sim {
    /// a live twitch tab, the box open, a room of a thousand emotes (`Zorkle` and 990 others), the pictures
    /// served late, the search answering late
    fn new(ask: fn(&str) -> (Vec<Emote>, bool)) -> Sim {
        let mut app = crate::special::tests::app();
        app.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        let room = (0..990)
            .map(|i| room_emote(&format!("Po{i:03}Room")))
            .chain([room_emote("Zorkle")]);
        app.emotes[0] = EmoteSet::from_list(room).into();
        app.store = Some(EmoteStore::test_live(8, 16));
        app.focus = 0;
        app.mode = InputMode::Insert;
        app.found.serve_late(ASK_LATE, ask);
        crate::mockimg::LATE_MS.store(FETCH_LATE, Ordering::Relaxed);
        Sim {
            app,
            term: Terminal::new(TestBackend::new(120, 40)).unwrap(),
            last_tick: Instant::now(),
            woke: true,
        }
    }

    /// does the box draw a picture now?
    fn picture(&self) -> bool {
        let mode = crate::draw::emote_mode(&self.app);
        let mut budget = crate::draw::budget(mode);
        !crate::boxpics::pictures(&self.app, mode, &mut budget).is_empty()
    }

    fn key(&mut self, code: KeyCode) {
        handle_key(&mut self.app, KeyEvent::new(code, KeyModifiers::NONE));
        self.woke = true;
    }

    /// one pass of the loop: what it does with no key waiting. true = it drew, and the box shows a picture
    fn pass(&mut self) -> bool {
        let dirty = self.woke;
        self.woke = false;
        let mut drew = false;
        let loaded = crate::feed::pump_loads(&mut self.app);
        crate::tabwarm::draft_loads(&mut self.app);
        let _ = loaded;
        if dirty {
            self.term
                .draw(|f| crate::draw::ui(f, &self.app))
                .expect("a test frame");
            drew = true;
        }
        if self.last_tick.elapsed() >= TICK {
            crate::found::pump(&mut self.app);
            crate::found::warm_tick(&mut self.app, Instant::now());
            self.last_tick = Instant::now();
            self.woke = true;
        }
        drew && self.picture()
    }

    /// how long the loop waits for a key before it looks again
    fn wait(&self) -> Duration {
        crate::sched::POLL
    }
}

/// type `word` and tab, on the clock above. the ms from the tab to the first frame that shows the picture
fn tab_to_picture(ask: fn(&str) -> (Vec<Emote>, bool), word: &str) -> f64 {
    let mut sim = Sim::new(ask);
    // the box's picture needs the draft's own pictures: the line is "hi <word>"
    let keys: Vec<char> = "hi ".chars().chain(word.chars()).collect();
    let t0 = Instant::now();
    let mut next = 0;
    let mut tab_at: Option<Instant> = None;
    let mut tab_done = false;
    sim.pass();
    loop {
        let now = Instant::now();
        // the next key (or the tab) is due: poll returns at once with it
        let due = match (next < keys.len(), tab_done) {
            (true, _) => t0 + KEY_EVERY * next as u32,
            (false, false) => t0 + KEY_EVERY * keys.len() as u32 - KEY_EVERY + TAB_AFTER,
            (false, true) => t0 + Duration::from_secs(30),
        };
        if now >= due {
            if next < keys.len() {
                sim.key(KeyCode::Char(keys[next]));
                next += 1;
            } else if !tab_done {
                sim.key(KeyCode::Tab);
                tab_done = true;
                tab_at = Some(Instant::now());
            }
        } else {
            std::thread::sleep(sim.wait().min(due - now));
        }
        if sim.pass() {
            if let Some(t) = tab_at {
                crate::mockimg::LATE_MS.store(0, Ordering::Relaxed);
                return t.elapsed().as_secs_f64() * 1e3;
            }
        }
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "the picture never came for {word}"
        );
    }
}

/// median and worst of `n` runs
fn runs(ask: fn(&str) -> (Vec<Emote>, bool), word: &str, n: usize) -> (f64, f64) {
    let mut v: Vec<f64> = (0..n).map(|_| tab_to_picture(ask, word)).collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (v[v.len() / 2], v[v.len() - 1])
}

// the clock tests share the cdn's delay (a static), so they run one after the other, in one test
#[test]
fn a_tabbed_emote_shows_its_picture_at_once() {
    let room = tab_to_picture(server, "Zork");
    println!("room emote never drawn: {room:.0}ms from tab to the picture");
    let catalog = tab_to_picture(server, "xyzzy");
    println!("a word only the catalog has: {catalog:.0}ms from tab to the picture");
}

#[test]
#[ignore]
fn tab_table() {
    for (what, ask, word) in [
        (
            "room emote never drawn      ",
            server as fn(&str) -> _,
            "Zork",
        ),
        ("catalog word, cut from whole", server, "xyzzy"),
        ("catalog word, every ask own ", server_capped, "xyzzy"),
    ] {
        let (mid, worst) = runs(ask, word, 7);
        println!("{what}  tab to picture: median {mid:>5.0}ms  worst {worst:>5.0}ms");
    }
}
