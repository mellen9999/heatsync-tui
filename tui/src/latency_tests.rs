//! what the viewer's own hands cost, from the key to the frame that shows the result.
//!
//! two halves, because a clock and a count fail differently:
//!  - the test below counts the WORK an action causes: frames until the screen settles, and the cells
//!    the terminal is told to rewrite (ratatui's own diff of the frame before and after, which is what
//!    goes down the wire). a count means the same on a busy runner and on a laptop, so this is the
//!    per-push gate. a budget is measured + headroom: past it, something does more work for the same key
//!  - `latency_table` is the stopwatch: median and p95 of every action in ms, printed, with a coarse
//!    ceiling per action (a drift or a hang, not a grade). ignored by default, run on the release build:
//!    `cargo test --release -p heatsync-tui latency_table -- --ignored --nocapture`. a single sample on a
//!    shared box is a reading of the box, so each action runs many times and the ceiling is on the fastest
//!
//! headless like every draw test here: a mock feed, no network, no ~/.config, a `TestBackend` for the
//! screen. no mouse drag, no resize bar and no tab drag exist in this app (the mouse is plain clicks), so the
//! drag rows of the site have no row here; the terminal's own resize is the nearest, and is measured.

use crate::app::{App, InputMode};
use crate::input::handle_key;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::{Channel, Platform};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::Terminal;
use std::time::Instant;

const W: u16 = 120;
const H: u16 = 40;
const ROWS: usize = 1000;
const FRAME_CAP: u32 = 6;

/// what one action cost
#[derive(Clone, Copy, Debug, Default)]
struct Cost {
    /// redraws until a redraw changed nothing
    frames: u32,
    /// cells the terminal was told to rewrite, across them
    cells: usize,
    /// milliseconds from the key to the last frame that changed something
    ms: f64,
}

impl Cost {
    fn add(&mut self, o: Cost) {
        self.frames += o.frames;
        self.cells += o.cells;
        self.ms += o.ms;
    }
}

pub(crate) struct Rig {
    pub(crate) app: App,
    pub(crate) term: Terminal<TestBackend>,
}

impl Rig {
    /// draw until a frame changes no cell
    fn settle(&mut self) -> Cost {
        self.settle_from(Instant::now())
    }

    fn settle_from(&mut self, t0: Instant) -> Cost {
        let mut c = Cost::default();
        for _ in 0..FRAME_CAP {
            let before: Buffer = self.term.backend().buffer().clone();
            self.term.draw(|f| crate::draw::ui(f, &self.app)).unwrap();
            let n = before.diff(self.term.backend().buffer()).len();
            if n == 0 {
                break;
            }
            c.frames += 1;
            c.cells += n;
            c.ms = t0.elapsed().as_secs_f64() * 1e3;
        }
        c
    }

    /// the input, then the screen
    fn act(&mut self, f: impl FnOnce(&mut App)) -> Cost {
        let t0 = Instant::now();
        f(&mut self.app);
        self.settle_from(t0)
    }

    fn key(&mut self, code: KeyCode) -> Cost {
        self.act(|a| {
            handle_key(a, KeyEvent::new(code, KeyModifiers::NONE));
        })
    }

    fn keys(&mut self, s: &str) -> Cost {
        let mut c = Cost::default();
        for ch in s.chars() {
            c.add(self.key(KeyCode::Char(ch)));
        }
        c
    }

    fn screen(&self) -> String {
        let b = self.term.backend().buffer();
        (0..H)
            .map(|y| (0..W).map(|x| b[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn emote(name: &str) -> Emote {
    Emote {
        name: name.into(),
        url: format!("u/{name}"),
        provider: "7tv".into(),
        id: name.into(),
        animated: false,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    }
}

/// the size of the catalogue a viewer really has: ~900 global + ~990 in the room
fn catalogue() -> EmoteSet {
    let all = (0..917)
        .map(|i| emote(&format!("Gl{i:03}Kappa")))
        .chain((0..990).map(|i| emote(&format!("Po{i:03}Room"))));
    EmoteSet::from_list(all)
}

fn fill(c: &mut Channel, who: &str, n: usize) {
    for i in 0..n {
        let mut m = crate::sendmark::stand_in(
            Platform::Twitch,
            &c.name.clone(),
            &format!("{who}{}", i % 23),
            &format!(
                "message {i} with some words in it, and a longer tail to wrap on a narrow pane"
            ),
            i as u64 + 1,
        );
        m.extra.send = None;
        m.extra.mine = false;
        m.uid = Some((i % 23).to_string());
        c.record(m, i as u64 + 1);
    }
}

/// two full channels, the emote catalogue loaded, the first frame drawn
pub(crate) fn rig() -> Rig {
    let mut app = crate::special::tests::app();
    app.channels = vec![
        Channel::new("x_7", Platform::Twitch, ROWS),
        Channel::new("ex_p5", Platform::Kick, ROWS),
    ];
    fill(&mut app.channels[0], "ann", ROWS);
    fill(&mut app.channels[1], "bob", ROWS);
    app.emotes = vec![catalogue().into(), EmoteSet::new().into()];
    app.focus = 0;
    app.mode = InputMode::Normal;
    // `HS_LAT_TMUX=1`: the first tab is a merged twitch + kick tab inside tmux's own sixel, the platform logos
    // built (the lines wear them, the box's chips too): what typing costs where pictures are counted
    if std::env::var_os("HS_LAT_TMUX").is_some() {
        use crate::emote::{logo, render::mark_key};
        app.channels[0].extra = vec![(Platform::Kick, "x_7".into())];
        let mut s = crate::emote::render::EmoteStore::test_store(8, 16).test_in_tmux();
        for p in [Platform::Twitch, Platform::Kick] {
            s.test_ready_sixel(&mark_key(logo::url(p)), &[60]);
        }
        // a line in tmux says one emote, as a lively room does: the frame's pictures run out in both builds
        s.test_ready_sixel("u/Po001Room", &[60]);
        // and a moderator's badge before the name, the logo and the badge one picture where tmux counts them
        const MOD: &str = "https://static-cdn.jtvnw.net/badges/v1/mod/2";
        s.test_ready_sixel(&crate::emote::render::badge_key(MOD), &[60]);
        let both = [logo::url(Platform::Twitch), MOD];
        s.test_ready_sixel(&crate::emote::render::run_key(&both).expect("a run"), &[60]);
        s.begin_frame();
        app.store = Some(s);
        app.badges = crate::badgepics::BadgePics::new(true);
        app.badges.seed(
            Platform::Twitch,
            "x_7",
            crate::badgepics::Map::twitch(&serde_json::json!({"badges": {"moderator/1": MOD}})),
        );
        for ch in &mut app.channels {
            for m in ch.messages.iter_mut() {
                m.text.push_str(" Po001Room");
                m.badges = vec![heatsync_core::Badge::from_name("moderator", 1).unwrap()];
            }
        }
    }
    let mut r = Rig {
        app,
        term: Terminal::new(TestBackend::new(W, H)).unwrap(),
    };
    r.settle();
    r
}

/// every action's name, in the order the table prints them
const ACTIONS: &[&str] = &[
    "send a line",
    "tab-complete an emote",
    "open the emote picker",
    "search the picker",
    "open a tab",
    "switch tab",
    "close a tab",
    "scroll a long chat",
    "open whispers",
    "open the inbox",
    "open a user card",
    "open the row menu",
    "resize the terminal",
];

/// one run of an action from a fresh screen (the setup is not counted): one entry per key and the frame it
/// caused; an action that is one answer (a typed line and its Enter) is one entry
fn run(name: &str) -> Vec<Cost> {
    let mut r = rig();
    let mut out = Vec::new();
    match name {
        "send a line" => {
            r.key(KeyCode::Char('i'));
            let text = "hello chat this is a test message";
            r.keys(text);
            out.push(r.key(KeyCode::Enter));
            // the line is on screen when the send is done
            assert!(r.screen().contains(text), "the sent line is drawn");
        }
        "tab-complete an emote" => {
            r.key(KeyCode::Char('i'));
            r.keys("hello Po");
            for _ in 0..12 {
                out.push(r.key(KeyCode::Tab));
            }
        }
        "open the emote picker" => {
            r.key(KeyCode::Char('i'));
            r.keys("/emotes");
            out.push(r.key(KeyCode::Enter));
            assert_eq!(r.app.mode, InputMode::Emotes);
        }
        "search the picker" => {
            r.key(KeyCode::Char('i'));
            r.keys("/emotes");
            r.key(KeyCode::Enter);
            r.key(KeyCode::Char('/'));
            for ch in "po01".chars() {
                out.push(r.key(KeyCode::Char(ch)));
            }
        }
        "open a tab" => out.push(r.act(|a| crate::input::open_channel(a, "kick:newroom"))),
        "switch tab" => out.push(r.key(KeyCode::Char('j'))),
        "close a tab" => out.push(r.key(KeyCode::Char('x'))),
        "scroll a long chat" => {
            for _ in 0..10 {
                out.push(r.key(KeyCode::PageUp));
            }
            for _ in 0..10 {
                out.push(r.key(KeyCode::PageDown));
            }
        }
        "open whispers" => {
            out.push(r.act(|a| crate::special::open(a, heatsync_core::TabKind::Whispers)))
        }
        "open the inbox" => {
            out.push(r.act(|a| crate::special::open(a, heatsync_core::TabKind::Mentions)))
        }
        "open a user card" => {
            r.key(KeyCode::Char('v'));
            r.key(KeyCode::Char('k'));
            out.push(r.key(KeyCode::Char('c')));
            assert_eq!(r.app.mode, InputMode::Card);
        }
        "open the row menu" => {
            r.key(KeyCode::Char('v'));
            r.key(KeyCode::Char('k'));
            out.push(r.key(KeyCode::Char('m')));
        }
        "resize the terminal" => {
            for i in 1..=20u16 {
                r.term.backend_mut().resize(W - i * 2, H);
                out.push(r.settle());
            }
        }
        _ => panic!("no such action: {name}"),
    }
    out
}

/// the worst single step of an action: the frame a hand feels is the worst one, not the average
fn worst(steps: &[Cost]) -> Cost {
    let mut w = Cost::default();
    for c in steps {
        w.frames = w.frames.max(c.frames);
        w.cells = w.cells.max(c.cells);
    }
    w
}

/// per action, for its worst step: frames to settle and cells the terminal is told to rewrite. measured on the
/// headless screen above (120x40, two full channels) plus headroom for a font that wraps one more line. a
/// number past it is more work for the same key, never a slower box: find it, don't raise it
const BUDGETS: &[(&str, u32, usize)] = &[
    ("send a line", 1, 750),
    ("tab-complete an emote", 1, 40),
    ("open the emote picker", 1, 3400),
    ("search the picker", 1, 1200),
    ("open a tab", 1, 3600),
    ("switch tab", 1, 200),
    ("close a tab", 1, 200),
    ("scroll a long chat", 1, 3100),
    ("open whispers", 1, 3600),
    ("open the inbox", 1, 3600),
    ("open a user card", 1, 3650),
    ("open the row menu", 1, 250),
    ("resize the terminal", 1, 4800),
];

#[test]
fn every_action_settles_and_stays_inside_its_work_budget() {
    let mut over = Vec::new();
    for name in ACTIONS {
        let steps = run(name);
        let w = worst(&steps);
        println!(
            "{name:<24} steps {:>2}  worst step: frames {:>2}  cells {:>5}",
            steps.len(),
            w.frames,
            w.cells
        );
        // an action that never draws anything proved nothing, and one that never stops asking for frames
        // never answers
        assert!(
            steps.iter().all(|c| c.frames > 0),
            "{name} left a step with no frame"
        );
        assert!(
            steps.iter().all(|c| c.frames < FRAME_CAP),
            "{name} did not settle"
        );
        let Some(&(_, frames, cells)) = BUDGETS.iter().find(|b| b.0 == *name) else {
            panic!("{name} has no work budget: measure it and add its row");
        };
        if w.frames > frames || w.cells > cells {
            over.push(format!(
                "{name}: {} frames / {} cells, budget {frames} / {cells}",
                w.frames, w.cells
            ));
        }
    }
    assert!(
        over.is_empty(),
        "more work than its budget:\n{}",
        over.join("\n")
    );
}

fn pct(v: &[f64], q: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    s[((s.len() as f64 * q) as usize).min(s.len() - 1)]
}

/// the fastest run of each action on the release build, in ms (a desktop pc, idle). the ceiling a run
/// is held to is 4x this plus 10ms: a drift, never a grade. the fastest of many runs is the only number that
/// belongs to the code, because load and a neighbour only ever add time
const FASTEST_MS: &[(&str, f64)] = &[
    ("send a line", 0.4),
    ("tab-complete an emote", 1.56),
    ("open the emote picker", 2.08),
    ("search the picker", 0.92),
    ("open a tab", 0.16),
    ("switch tab", 0.39),
    ("close a tab", 0.63),
    ("scroll a long chat", 0.43),
    ("open whispers", 0.15),
    ("open the inbox", 0.16),
    ("open a user card", 0.19),
    ("open the row menu", 0.76),
    ("resize the terminal", 0.44),
];

#[test]
#[ignore]
fn latency_table() {
    const RUNS: usize = 12;
    let mut over = Vec::new();
    for name in ACTIONS {
        // every run of every step; and each step's own fastest run: the number held to the ceiling is the
        // slowest step's best, so a cheap step beside a dear one can not hide it
        let (mut ms, mut best_of_step) = (Vec::new(), Vec::new());
        for _ in 0..RUNS {
            for (i, c) in run(name).iter().enumerate().filter(|(_, c)| c.frames > 0) {
                ms.push(c.ms);
                if best_of_step.len() <= i {
                    best_of_step.resize(i + 1, f64::MAX);
                }
                best_of_step[i] = f64::min(best_of_step[i], c.ms);
            }
        }
        let best = best_of_step
            .iter()
            .copied()
            .filter(|b| *b < f64::MAX)
            .fold(0.0, f64::max);
        println!(
            "{name:<24} n {:>3}  min {:>7.2}  median {:>7.2}  p95 {:>7.2}  max {:>7.2} ms",
            ms.len(),
            best,
            pct(&ms, 0.5),
            pct(&ms, 0.95),
            pct(&ms, 1.0)
        );
        if let Some(&(_, base)) = FASTEST_MS.iter().find(|b| b.0 == *name) {
            if best > base * 4.0 + 10.0 {
                over.push(format!("{name}: fastest {best:.2}ms, recorded {base}ms"));
            }
        }
    }
    assert!(
        over.is_empty(),
        "slower than its recorded fastest run, past the margin:\n{}",
        over.join("\n")
    );
}
