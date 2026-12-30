//! the pictures a first tab lands on, built before the tab: the emotes you send most, your own and the global
//! sets (twitch, 7tv, bttv, ffz), so tab on "kappa" puts the picture in the box, not its name for the length of
//! a download and a build. the open room's own set is warmed too, short names first and capped (a big room is
//! thousands of files; the next five steps of every tab are loaded as it walks, `tabwarm`), and follows the tab.
//! which files, and in what order, is `heatsync_core::warm`.
//!
//! never on a key: this runs once per set load, at idle (3s after the last change), in small chunks a moment
//! apart. nothing in `input`, a key or a tab reaches it; the loop's pass only compares three sizes. a picture is
//! the key the box draws (the address), never one that is blocked, flagged or not https. a newer run keeps what it
//! still wants, in its own order, within the cap, and lets the rest go back to the lru (`EmoteStore::unhold`).

use std::collections::{HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use crate::app::App;

/// files started per slice, and the pause between slices: a few hundred small files never arrive as one burst.
const CHUNK: usize = 10;
const GAP: Duration = Duration::from_millis(150);
/// after the sets last changed, before the first slice: short, so a first tab soon after start finds the globals warm; the first rows ask for their own pictures before it.
const IDLE: Duration = Duration::from_millis(800);
/// encoded bytes the held pictures may weigh: an animated emote is hundreds of frames, and the store's own 48MB
/// is not for pictures nobody has pressed tab on yet.
const HELD_BYTES: usize = 8 << 20;

#[derive(Default)]
pub(crate) struct EmoteWarm {
    /// the sizes the sets had at the last pass (globals, yours, the room's native, the room's own, the tab on
    /// screen): a change is a set loading or a room switched to.
    stamp: Option<(usize, usize, usize, usize, usize)>,
    /// when the next slice runs.
    pub(crate) due: Option<Instant>,
    /// the sets changed since the plan was made.
    dirty: bool,
    /// the plan the run in hand (or the last one) was made from.
    sig: u64,
    /// the files of the run still to start, best first.
    todo: VecDeque<String>,
    /// the pictures this run holds, in its order.
    taken: Vec<String>,
    /// the pictures the last finished run holds.
    held: Vec<String>,
}

/// one pass of the loop: compare the sizes (nothing is read or built here), and run a slice when one is due.
pub(crate) fn pass(app: &mut App, now: Instant) {
    let stamp = (
        app.globals.global_len(),
        app.offered().len(),
        app.set_here().native().len(),
        app.set_here().room_len(),
        app.focus,
    );
    let w = &mut app.emote_warm;
    if w.stamp != Some(stamp) {
        w.stamp = Some(stamp);
        w.dirty = true;
        if w.due.is_none() && w.todo.is_empty() {
            w.due = Some(now + IDLE);
        }
    }
    if w.due.is_some_and(|t| t <= now) {
        slice(app, now);
    }
}

/// the plan is made: a new one starts a run, the same one as the last is nothing.
fn plan(app: &mut App) {
    app.emote_warm.dirty = false;
    let files = heatsync_core::warm::files(
        app.set_here(),
        &app.globals,
        app.offered(),
        Some((&app.usage, crate::clock::now_secs())),
    );
    let mut h = DefaultHasher::new();
    files.hash(&mut h);
    let sig = h.finish();
    let w = &mut app.emote_warm;
    if sig != w.sig {
        w.sig = sig;
        w.taken.clear();
        w.todo = files.into();
    }
}

/// the next few files start loading.
fn slice(app: &mut App, now: Instant) {
    app.emote_warm.due = None;
    if app.emote_warm.todo.is_empty() {
        if !app.emote_warm.dirty {
            return;
        }
        plan(app);
        if app.emote_warm.todo.is_empty() {
            return;
        }
    }
    let App {
        store,
        emote_warm: w,
        ..
    } = app;
    let Some(store) = store else {
        w.todo.clear();
        return;
    };
    if store.held_bytes() >= HELD_BYTES {
        w.todo.clear();
    }
    let mut started = 0;
    while started < CHUNK {
        let Some(key) = w.todo.pop_front() else { break };
        started += usize::from(store.warm(&key));
        w.taken.push(key);
    }
    if w.todo.is_empty() {
        // the run ended: what it did not take goes back to the lru, and a set that landed meanwhile asks again
        let kept: HashSet<&String> = w.taken.iter().collect();
        for old in w.held.iter().filter(|k| !kept.contains(k)) {
            store.unhold(old);
        }
        w.held = std::mem::take(&mut w.taken);
        if w.dirty {
            w.due = Some(now + IDLE);
        }
    } else {
        w.due = Some(now + GAP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, Feed, InputMode};
    use crate::emote::render::EmoteStore;
    use crate::input::handle_key;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use heatsync_core::emote::{Emote, EmoteSet};
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::channel;

    /// a wall clock on a busy box reads the box: the work counts below are what hold on every runner, and this
    /// ceiling only catches a hang (release and debug builds differ several times over)
    const CEILING_MS: f64 = if cfg!(debug_assertions) { 400.0 } else { 40.0 };

    fn em(name: &str, provider: &str, n: usize) -> Emote {
        let mut e = heatsync_core::emote::msg_ref(
            name,
            &format!("https://cdn.test/{provider}/{n}.webp"),
            provider,
            false,
        )
        .unwrap();
        e.id = format!("{n}");
        e
    }

    /// the cdn is served a few ms late for as long as a test holds this; every other url would go to the
    /// network, so nothing here runs without it
    struct Cdn {
        _held: std::sync::MutexGuard<'static, ()>,
    }

    impl Cdn {
        fn up() -> Cdn {
            let g = crate::mockimg::CLOCK
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            crate::mockimg::LATE_MS.store(2, Ordering::Relaxed);
            Cdn { _held: g }
        }
    }

    impl Drop for Cdn {
        fn drop(&mut self) {
            crate::mockimg::LATE_MS.store(0, Ordering::Relaxed);
        }
    }

    /// a live twitch tab, the box open, the room's 2.5k and the globals' 1.5k (the fixture of
    /// `a_first_tab_press_in_a_big_room_answers_in_a_few_ms`) with a twitch `Kappa` among the globals. the loaders
    /// are real
    fn app() -> App {
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        let mut g: Vec<Emote> = (0..1500)
            .map(|i| em(&format!("Gl{i:04}Kappa"), "7tv", i))
            .collect();
        g.push(em("Kappa", "twitch", 25));
        a.globals = EmoteSet::from_global_list(g.clone());
        let mut set =
            EmoteSet::from_list((0..2500).map(|i| em(&format!("Po{i:04}Room"), "ffz", 5000 + i)));
        set.merge(EmoteSet::from_global_list(g));
        a.emotes[0] = set.into();
        a.store = Some(EmoteStore::test_live_n(8, 16, 2));
        a.focus = 0;
        a.mode = InputMode::Insert;
        a
    }

    fn tab(a: &mut App) {
        handle_key(a, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    }

    fn keys(a: &mut App, text: &str) {
        for c in text.chars() {
            handle_key(a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
    }

    /// does the box draw a picture now?
    fn picture(a: &App) -> bool {
        let mode = crate::draw::emote_mode(a);
        let mut budget = crate::draw::budget(mode);
        !crate::boxpics::pictures(a, mode, &mut budget).is_empty()
    }

    /// the loaders finish what they were asked
    fn settle(a: &mut App) {
        let t0 = Instant::now();
        while a.store.as_ref().unwrap().loading() {
            a.store.as_mut().unwrap().pump();
            assert!(t0.elapsed().as_secs() < 20, "the loads never finished");
            std::thread::sleep(Duration::from_millis(1));
        }
        a.store.as_mut().unwrap().pump();
    }

    /// the warm to its end, a slice at a time as it comes due (the clock is moved, not waited): the pictures each
    /// slice started, and what it left held
    fn run(a: &mut App) -> Vec<usize> {
        let mut slices = Vec::new();
        for _ in 0..200 {
            pass(a, Instant::now());
            let Some(due) = a.emote_warm.due else { break };
            let before = a.store.as_ref().unwrap().test_len();
            // the moment it is due
            pass(a, due.max(Instant::now()));
            slices.push(a.store.as_ref().unwrap().test_len() - before);
            settle(a);
        }
        slices
    }

    /// "hi kap", then tab: (ms for the text, the box draws the picture, a picture was asked for at the press)
    fn first_tab(a: &mut App) -> (f64, bool, bool) {
        keys(a, "hi kap");
        let before = a.store.as_ref().unwrap().test_len();
        let t0 = Instant::now();
        tab(a);
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        assert!(a.line.text().starts_with("hi Kappa"), "{}", a.line.text());
        let drawn = picture(a);
        crate::tabwarm::wake(a);
        (ms, drawn, a.store.as_ref().unwrap().test_len() > before)
    }

    /// how long after the sets land a first tab on the twitch `Kappa` finds it warm (the clock is not waited: the
    /// slice it starts in, times the pause, after the idle wait; a few ms of loading come on top)
    fn warm_at_ms(a: &mut App) -> u64 {
        run(a);
        let at = a
            .emote_warm
            .held
            .iter()
            .position(|k| k == "https://cdn.test/twitch/25.webp")
            .expect("kappa is warmed");
        IDLE.as_millis() as u64 + (at / CHUNK) as u64 * GAP.as_millis() as u64
    }

    #[test]
    fn a_global_is_warm_about_a_second_after_the_sets_land_and_two_with_80_used_names_ahead_of_it()
    {
        let _cdn = Cdn::up();
        let mut bare = app();
        let bare_ms = warm_at_ms(&mut bare);
        let mut used = app();
        let now = crate::clock::now_secs();
        for i in 100..180 {
            used.usage.note(&format!("7tv:{i}"), now);
        }
        let used_ms = warm_at_ms(&mut used);
        println!("kappa warm after the sets land: {bare_ms}ms bare, {used_ms}ms with 80 used names first");
        assert!(bare_ms <= 1000, "{bare_ms}");
        assert!(used_ms <= 2200, "{used_ms}");
    }

    // before: a cold first tab has its text at once, and the picture is the word until a download and a build land
    #[test]
    fn a_cold_first_tab_has_its_text_at_once_and_the_word_for_the_picture() {
        let _cdn = Cdn::up();
        let mut a = app();
        let (ms, drawn, asked) = first_tab(&mut a);
        println!("cold first tab: text in {ms:.1}ms, picture drawn at the press: {drawn}, asked after: {asked}");
        assert!(ms < CEILING_MS, "{ms:.1}ms");
        assert!(!drawn, "nothing warmed it: the box shows the word");
        assert!(asked, "the press asked for the picture then");
    }

    // a landed set arms the warm, nothing loads before idle, then 10 files a slice: what you send first, then the
    // twitch globals, then 7tv's; at most 600
    #[test]
    fn the_warm_loads_used_then_the_globals_at_idle_in_chunks_capped_and_in_order() {
        let _cdn = Cdn::up();
        let mut a = app();
        let now = crate::clock::now_secs();
        a.usage.note("7tv:7", now);
        a.usage.note("7tv:7", now);
        a.usage.note("7tv:3", now);
        pass(&mut a, Instant::now());
        let due = a.emote_warm.due.expect("a set landing arms the warm");
        assert!(
            due > Instant::now() + IDLE - Duration::from_millis(100),
            "at idle, not now"
        );
        assert_eq!(
            a.store.as_ref().unwrap().test_len(),
            0,
            "arming loads nothing"
        );
        let slices = run(&mut a);
        assert!(slices.iter().all(|n| *n <= CHUNK), "{slices:?}");
        assert_eq!(
            slices.iter().sum::<usize>(),
            heatsync_core::warm::MAX + heatsync_core::warm::ROOM_MAX
        );
        let held = &a.emote_warm.held;
        assert_eq!(
            held.len(),
            heatsync_core::warm::MAX + heatsync_core::warm::ROOM_MAX,
            "capped"
        );
        assert_eq!(
            held[0], "https://cdn.test/7tv/7.webp",
            "what you send most leads"
        );
        assert_eq!(held[1], "https://cdn.test/7tv/3.webp");
        assert_eq!(
            held[2], "https://cdn.test/twitch/25.webp",
            "then the twitch globals"
        );
        assert!(
            held[3].contains("/ffz/"),
            "then the open room's first, in turn: {}",
            held[3]
        );
        assert!(held[4].contains("/7tv/"), "then 7tv's: {}", held[4]);
        assert!(
            held.iter().all(|k| a.store.as_ref().unwrap().is_ready(k)),
            "all built"
        );
        assert!(a.emote_warm.due.is_none(), "the run ended");
    }

    // after: the same first tab finds the picture built: drawn at the press, nothing asked, the text as fast
    #[test]
    fn a_first_tab_after_the_warm_draws_the_picture_with_no_word_in_its_place() {
        let _cdn = Cdn::up();
        let mut a = app();
        run(&mut a);
        let (ms, drawn, asked) = first_tab(&mut a);
        println!("first tab after the warm: text in {ms:.1}ms, picture drawn at the press: {drawn}, asked after: {asked}");
        assert!(ms < CEILING_MS, "{ms:.1}ms");
        assert!(drawn, "the box draws the picture at the press");
        assert!(!asked, "and the press asked for nothing");
    }

    // keys and a tab queue nothing, on a fresh window and after the warm
    #[test]
    fn keys_and_a_tab_queue_nothing_and_arm_nothing() {
        let _cdn = Cdn::up();
        let mut a = app();
        for _ in 0..20 {
            keys(&mut a, "Kapp");
            crate::tabwarm::wake(&mut a);
        }
        assert_eq!(
            a.store.as_ref().unwrap().test_len(),
            0,
            "a burst of keys loads nothing"
        );
        run(&mut a);
        let (held, cached) = (
            a.emote_warm.held.clone(),
            a.store.as_ref().unwrap().test_len(),
        );
        for _ in 0..5 {
            keys(&mut a, " zzq");
            crate::tabwarm::wake(&mut a);
            tab(&mut a);
            crate::tabwarm::wake(&mut a);
        }
        let w = &a.emote_warm;
        assert!(
            w.due.is_none() && w.todo.is_empty() && !w.dirty,
            "a key or a tab arms nothing"
        );
        assert_eq!(w.held, held);
        assert!(
            a.store.as_ref().unwrap().test_len() <= cached + 1,
            "no new picture but the one a tab lands on"
        );
    }

    // the same sets again are nothing; a changed plan keeps what it still wants, in its own order, within the
    // cap, and lets the tail go back to the lru
    #[test]
    fn a_newer_run_keeps_what_it_wants_and_lets_the_rest_go() {
        let _cdn = Cdn::up();
        let mut a = app();
        run(&mut a);
        let first = a.emote_warm.held.clone();
        pass(&mut a, Instant::now());
        assert!(
            a.emote_warm.due.is_none(),
            "the same sets: nothing is armed"
        );
        // a global lands that leads the twitch list
        let mut g: Vec<Emote> = (0..1500)
            .map(|i| em(&format!("Gl{i:04}Kappa"), "7tv", i))
            .collect();
        g.push(em("Kappa", "twitch", 25));
        g.push(em("Aa", "twitch", 1));
        a.globals = EmoteSet::from_global_list(g);
        let sent = a.store.as_ref().unwrap().test_len();
        run(&mut a);
        let second = &a.emote_warm.held;
        assert_eq!(
            second.len(),
            heatsync_core::warm::MAX + heatsync_core::warm::ROOM_MAX,
            "within the cap"
        );
        assert_eq!(second[0], "https://cdn.test/twitch/1.webp", "its own order");
        assert!(
            a.store.as_ref().unwrap().test_len() - sent <= 2,
            "only what is new loads"
        );
        let store = a.store.as_ref().unwrap();
        assert!(store.is_held(&first[10]), "what it still wants stays held");
        assert!(
            !store.is_held(first.last().unwrap()),
            "the tail fell off the cap and is let go"
        );
    }

    /// the open room's own emote: tab on it after the warm draws the picture at the press, asking for nothing
    #[test]
    fn a_first_tab_on_the_open_rooms_own_emote_draws_the_picture_after_the_warm() {
        let _cdn = Cdn::up();
        let mut a = app();
        run(&mut a);
        keys(&mut a, "hi po0003r");
        let before = a.store.as_ref().unwrap().test_len();
        tab(&mut a);
        assert!(
            a.line.text().starts_with("hi Po0003Room"),
            "{}",
            a.line.text()
        );
        assert!(picture(&a), "the box draws the picture, not the word");
        crate::tabwarm::wake(&mut a);
        assert_eq!(
            a.store.as_ref().unwrap().test_len(),
            before,
            "and the press asked for nothing"
        );
    }

    /// a room's list landing, or another tab on screen, is a set change: the warm looks again at idle
    #[test]
    fn a_room_landing_or_a_tab_switch_arms_the_warm() {
        let _cdn = Cdn::up();
        let mut a = app();
        run(&mut a);
        pass(&mut a, Instant::now());
        assert!(a.emote_warm.due.is_none(), "settled");
        let mut set = heatsync_core::emote::EmoteSet::from_list(
            (0..10).map(|i| em(&format!("Nw{i}"), "ffz", 9000 + i)),
        );
        set.merge(a.globals.clone());
        a.emotes[0] = set.into();
        pass(&mut a, Instant::now());
        assert!(a.emote_warm.due.is_some(), "the room's own set changed");
    }
}
