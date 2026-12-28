//! the long-run soak: a busy fake chat for most of an hour, memory + cpu + frame time every minute, and what a
//! typed key and a Tab cost every five. ignored by default (it takes `HS_SOAK_MINUTES`, 45 unless told).
//!
//!   bun scripts/soak-frames.ts /tmp/soak.jsonl 160000 1 bare     (the heatsync-extension repo; bare = one frame a line)
//!   cargo test --release -p heatsync-tui --no-run
//!   HS_SOAK_FRAMES=/tmp/soak.bare.jsonl HS_SOAK_OUT=/tmp/soak-out HOME=/tmp/soak-home \
//!     XDG_CONFIG_HOME=/tmp/soak-home/c XDG_CACHE_HOME=/tmp/soak-home/k \
//!     unshare -rn <the test binary> soak_run --ignored --nocapture
//!
//! unshare -rn: a net namespace with no route out. the picture loaders and the paints fetch still run their
//! real threads and fail at once, so nothing leaves the box (and nothing reaches a real chat).
//!
//! the real loop in miniature, as `tabtime_tests` does: six tabs (two twitch, two kick, one youtube, one merged
//! twitch + kick + youtube), frames parsed by `proto::parse` and handed up by `net::forward` exactly as the
//! socket thread does, `drain_feed` behind the chat gate (a batch every 250ms, 500ms while typing), the data
//! tick every 200ms, the picture store with real loader threads (pictures are `mock:` squares and spinners, and
//! the heatsync + twitch ones are put in the picture cache first), a draw whenever something changed.
//! what it cannot say: how a real terminal takes the bytes.

use crate::app::{App, Feed, InputMode};
use crate::emote::render::EmoteStore;
use crate::input::handle_key;
use crate::net::{forward, ChatEvent};
use crate::paints::UserLook;
use crate::sched::ChatGate;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::{proto, Channel, Platform};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};

const LINES_PER_SEC: f64 = 50.0;
const TICK: Duration = Duration::from_millis(200);
const SAMPLE: Duration = Duration::from_secs(60);
const KEYS_EVERY: Duration = Duration::from_secs(300);
const KEY_GAP: Duration = Duration::from_millis(90);

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// resident, anonymous and file-backed kilobytes, and the thread count, from /proc
fn mem() -> (u64, u64, u64, u64) {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = |k: &str| {
        s.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    (kb("VmRSS:"), kb("RssAnon:"), kb("RssFile:"), kb("Threads:"))
}

/// cpu seconds this process has used (user + system, every thread)
fn cpu_secs() -> f64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let after = s.rsplit(") ").next().unwrap_or("");
    let f: Vec<&str> = after.split_whitespace().collect();
    // fields 14 and 15 of the line, counted from the state letter at index 0 here
    let t = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    (t(11) + t(12)) / 100.0
}

fn pct(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() as f64 * q) as usize).min(v.len() - 1)]
}

/// the room catalogue the generator's `--emotes` prints, as the room's emote set
fn catalogue(tab: usize) -> EmoteSet {
    let raw: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string(
            env("HS_SOAK_EMOTES")
                .expect("HS_SOAK_EMOTES = the output of `bun scripts/soak-frames.ts --emotes`"),
        )
        .unwrap(),
    )
    .unwrap();
    let list = raw.iter().enumerate().map(|(i, e)| {
        let animated = e["animated"].as_bool().unwrap_or(false);
        // a picture of its own per room, so the cache sees as many as a viewer of six rooms would
        let url = if animated {
            "mock:spin".to_string()
        } else {
            format!("mock:sq:{}", 1000 + tab * 100 + i)
        };
        let mut em = serde_json::from_value::<Emote>(json!({
            "name": e["name"], "url": url, "provider": e["provider"], "id": e["id"],
            "animated": animated, "zeroWidth": e["zw"].as_bool().unwrap_or(false),
        }))
        .unwrap();
        em.global = false;
        em
    });
    EmoteSet::from_list(list)
}

/// a painted look: an animated heatsync paint
fn paint_look(i: usize) -> UserLook {
    let end = ["#d70000", "#00d7d7", "#8787ff"][i % 3];
    let spec = json!({"v": 1, "base": {"type": "linear", "angle": 90, "stops": [
        {"color": "#ff8700", "pos": 0}, {"color": end, "pos": 100}]},
        "effects": [{"id": "pan", "speed": 1}], "glow": null});
    UserLook {
        paint: heatsync_core::paint::Paint::from_heatsync(&spec),
        ..Default::default()
    }
}

struct Soak {
    app: App,
    term: Terminal<TestBackend>,
    tx: Sender<ChatEvent>,
    gate: ChatGate,
    sweep: crate::feed::Sweep,
    last_tick: Instant,
    woke: bool,
    draws: Vec<f64>,
    drained: Vec<f64>,
}

impl Soak {
    fn new() -> Soak {
        let mut app = crate::special::tests::app();
        let (tx, rx) = channel();
        app.feed = Feed::Live {
            rx,
            start: Instant::now(),
            connected: true,
        };
        let cap = crate::SCROLLBACK;
        let yta = "UCsoakyta00000000000000".to_string() + "a";
        let ytm = "UCsoakmix000000000000000".to_string();
        let mut chans = vec![
            Channel::new("soaktwa", Platform::Twitch, cap),
            Channel::new("soaktwb", Platform::Twitch, cap),
            Channel::new("soakkka", Platform::Kick, cap),
            Channel::new(&yta[..24], Platform::Youtube, cap),
            Channel::new("soakmix", Platform::Twitch, cap),
            Channel::new("soakkkb", Platform::Kick, cap),
        ];
        chans[4].extra = vec![
            (Platform::Kick, "soakmix".into()),
            (Platform::Youtube, ytm[..24].into()),
        ];
        app.emotes = (0..chans.len()).map(|i| catalogue(i).into()).collect();
        app.channels = chans;
        app.store = Some(EmoteStore::test_live(8, 16));
        // the forty painted chatters
        for u in 0..40 {
            app.paints
                .insert_for_test(&(u + 1).to_string(), paint_look(u));
        }
        app.focus = 0;
        app.mode = InputMode::Normal;
        Soak {
            app,
            term: Terminal::new(TestBackend::new(140, 45)).unwrap(),
            tx,
            gate: ChatGate::default(),
            sweep: crate::feed::Sweep::default(),
            last_tick: Instant::now(),
            woke: true,
            draws: Vec::new(),
            drained: Vec::new(),
        }
    }

    /// one frame off the socket thread: parsed and handed up, as `net::session` does
    fn line(&self, raw: &str) {
        let ev = proto::parse(raw);
        assert!(forward(ev, &self.tx), "the app dropped its feed");
    }

    /// one pass of the loop: chat (behind the gate), the loads, the tick, a draw when something changed
    fn pass(&mut self) {
        let now = Instant::now();
        let mut dirty = self.woke;
        self.woke = false;
        if self.gate.due(now) {
            let t = Instant::now();
            if crate::feed::drain_feed(&mut self.app) {
                self.gate.mark(now);
                dirty = true;
                self.drained.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }
        // the paints fetch answers (no route out here): each chatter heard of is cached as a look with nothing set,
        // so the cache fills to its cap as it does against the server
        for c in &self.app.channels {
            for m in c.messages.iter().rev().take(40) {
                if let Some(u) = m
                    .uid
                    .as_deref()
                    .filter(|u| self.app.paints.cached(u).is_none())
                {
                    self.app.paints.insert_for_test(u, UserLook::default());
                }
            }
        }
        dirty |= crate::feed::pump_loads(&mut self.app);
        if let Some(c) = self.app.channels.get_mut(self.app.focus) {
            c.mark_seen();
        }
        if self.last_tick.elapsed() >= TICK {
            crate::feed::tick_advance(&mut self.app, &mut self.sweep);
            self.last_tick = Instant::now();
            dirty = true;
        }
        if dirty
            || crate::draw::emote_mode(&self.app)
                .next_flip_in()
                .is_some_and(|d| d.is_zero())
        {
            self.draw();
        }
    }

    fn draw(&mut self) {
        let t = Instant::now();
        let area = self
            .term
            .draw(|f| crate::draw::ui(f, &self.app))
            .expect("a test frame")
            .area;
        if let Some(store) = &self.app.store {
            let _ = store.take_uploads();
            let _ = store.blit(area, &mut std::io::sink());
        }
        self.draws.push(t.elapsed().as_secs_f64() * 1e3);
    }

    /// a key: from the press to the frame that shows it (what it asks of the loop, drained chat included)
    fn key(&mut self, code: KeyCode) -> f64 {
        let t0 = Instant::now();
        self.gate.note_key(t0);
        handle_key(&mut self.app, KeyEvent::new(code, KeyModifiers::NONE));
        self.woke = true;
        self.pass();
        t0.elapsed().as_secs_f64() * 1e3
    }
}

#[test]
#[ignore]
fn soak_run() {
    let frames = env("HS_SOAK_FRAMES")
        .expect("HS_SOAK_FRAMES = a bare frames file from scripts/soak-frames.ts");
    let out = env("HS_SOAK_OUT").expect("HS_SOAK_OUT = a folder for the csv files");
    let minutes: f64 = env("HS_SOAK_MINUTES")
        .and_then(|v| v.parse().ok())
        .unwrap_or(45.0);
    let rate: f64 = env("HS_SOAK_RATE")
        .and_then(|v| v.parse().ok())
        .unwrap_or(LINES_PER_SEC);
    std::fs::create_dir_all(&out).unwrap();
    // a picture cache the loaders find the heatsync + twitch pictures in (a cdn that answers at once)
    for n in 0..400 {
        let url = format!("https://cdn.heatsync.org/emote/Hs{n:03}x.webp");
        let b = crate::mockimg::bytes(&format!("mock:sq:{}", 5000 + n)).unwrap();
        crate::imgcache::put(&url, &b);
    }
    let mut soak = Soak::new();
    let mut min_csv = File::create(format!("{out}/minutes.csv")).unwrap();
    writeln!(
        min_csv,
        "t_s,rss_kb,anon_kb,file_kb,threads,cpu_pct,lines,draws,draw_mean_ms,draw_p99_ms,draw_max_ms,drain_n,drain_mean_ms,drain_p99_ms,pictures,held_bytes,rows"
    )
    .unwrap();
    let mut key_csv = File::create(format!("{out}/keys.csv")).unwrap();
    writeln!(key_csv, "t_s,kind,ms").unwrap();

    let mut src = BufReader::new(File::open(&frames).unwrap()).lines();
    let began = Instant::now();
    let total = Duration::from_secs_f64(minutes * 60.0);
    let (mut fed, mut fed_min) = (0u64, 0u64);
    let mut next_sample = SAMPLE;
    let keys_every = env("HS_SOAK_KEYS_SECS")
        .and_then(|v| v.parse().ok())
        .map_or(KEYS_EVERY, Duration::from_secs);
    let mut next_keys = keys_every;
    let (mut cpu0, mut t0) = (cpu_secs(), Instant::now());
    while began.elapsed() < total {
        let el = began.elapsed();
        // the lines due by now
        let due = (el.as_secs_f64() * rate) as u64;
        while fed < due {
            let Some(Ok(l)) = src.next() else {
                panic!("the frames file ran out at line {fed}: make it longer")
            };
            soak.line(&l);
            fed += 1;
            fed_min += 1;
        }
        soak.pass();
        if el >= next_keys {
            next_keys += keys_every;
            // 50 keys typed in the box while the chat flows, and the Tabs between them
            let t = el.as_secs();
            soak.app.focus = 0;
            let mut plain = 0;
            while plain < 50 {
                soak.app.line = Default::default();
                soak.app.mode = InputMode::Normal;
                soak.key(KeyCode::Char('i'));
                for ch in "hi Sv0".chars() {
                    let ms = soak.key(KeyCode::Char(ch));
                    writeln!(key_csv, "{t},key,{ms:.3}").unwrap();
                    plain += 1;
                    pace(&mut soak, &mut src, &mut fed, &mut fed_min, began, rate);
                }
                for _ in 0..2 {
                    let ms = soak.key(KeyCode::Tab);
                    writeln!(key_csv, "{t},tab,{ms:.3}").unwrap();
                    pace(&mut soak, &mut src, &mut fed, &mut fed_min, began, rate);
                }
            }
            soak.app.line = Default::default();
            soak.app.mode = InputMode::Normal;
            key_csv.flush().unwrap();
        }
        if el >= next_sample {
            next_sample += SAMPLE;
            let (rss, anon, file, threads) = mem();
            let (cpu1, now) = (cpu_secs(), Instant::now());
            let cpu = (cpu1 - cpu0) / now.duration_since(t0).as_secs_f64() * 100.0;
            (cpu0, t0) = (cpu1, now);
            let mean = |v: &[f64]| {
                if v.is_empty() {
                    0.0
                } else {
                    v.iter().sum::<f64>() / v.len() as f64
                }
            };
            let (pics, held) = soak
                .app
                .store
                .as_ref()
                .map_or((0, 0), |s| (s.test_len(), s.held_bytes()));
            writeln!(
                min_csv,
                "{},{rss},{anon},{file},{threads},{cpu:.1},{fed_min},{},{:.3},{:.3},{:.3},{},{:.3},{:.3},{pics},{held},{}",
                el.as_secs(),
                soak.draws.len(),
                mean(&soak.draws),
                pct(&mut soak.draws.clone(), 0.99),
                pct(&mut soak.draws.clone(), 1.0),
                soak.drained.len(),
                mean(&soak.drained),
                pct(&mut soak.drained.clone(), 0.99),
                soak.app.channels.iter().map(|c| c.messages.len()).sum::<usize>(),
            )
            .unwrap();
            min_csv.flush().unwrap();
            soak.draws.clear();
            soak.drained.clear();
            fed_min = 0;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    println!(
        "soak done: {fed} lines in {:.0}s",
        began.elapsed().as_secs_f64()
    );
}

/// between keys the chat keeps coming and the loop keeps its pace: lines due, passes, until the next key's turn
fn pace(
    soak: &mut Soak,
    src: &mut std::io::Lines<BufReader<File>>,
    fed: &mut u64,
    fed_min: &mut u64,
    began: Instant,
    rate: f64,
) {
    let until = Instant::now() + KEY_GAP;
    while Instant::now() < until {
        let due = (began.elapsed().as_secs_f64() * rate) as u64;
        while *fed < due {
            let Some(Ok(l)) = src.next() else { return };
            soak.line(&l);
            *fed += 1;
            *fed_min += 1;
        }
        soak.pass();
        std::thread::sleep(Duration::from_millis(8));
    }
}
