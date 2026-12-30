//! when chat may repaint. a busy channel scrolls the whole chat area on every
//! line, and over mosh (slow, lossy phone link) screen diffs queue ahead of the
//! keystroke echo. so chat updates are throttled leading-edge: the first line
//! after a lull shows at once, the rest are batched into one frame per gap — a
//! wider gap while the composer is being typed in, so a key repaints only the
//! input line.

use std::time::{Duration, Instant};

/// min time between chat repaints on a busy channel (4fps).
pub const CHAT_GAP: Duration = Duration::from_millis(250);
/// the same, while typing in the composer (2fps).
pub const TYPING_GAP: Duration = Duration::from_millis(500);
/// how long after the last key the composer still counts as being typed in.
pub const TYPING_HOLD: Duration = Duration::from_millis(1500);
/// how often the loop looks for new chat when nothing else wakes it — the
/// latency a line on a quiet channel can wait.
pub const POLL: Duration = Duration::from_millis(50);

/// how often the loop looks while a picture or an answer the box is waiting on is on its way: what a tab's
/// picture waits past its own load (a crossterm read cannot be woken from another thread, so the loop
/// looks; 10ms costs a pass of cheap checks and only while one is out).
pub const HOT: Duration = Duration::from_millis(10);

/// the fastest the loop repaints for animations (~60fps, what a screen shows), whatever the pictures
/// ask: every animation flips on its own clock, so with dozens on screen the
/// soonest flip is always about now and the loop would spin at thousands of
/// draws a second. a file that flips every 20ms plays at its 50fps; it was 33ms
/// (30fps), which drew such a file 30 times a second and stepped over a third
/// of its frames. the hard limit past this is the terminal: see [`wait_for`].
pub const FRAME_CAP: Duration = Duration::from_millis(16);

/// how long the loop sleeps: until the soonest flip, but never under the frame
/// cap or twice what the last draws cost (keeps the pty at most ~half busy: a
/// sixel or kitty frame that takes 40ms to write plays at 12fps whatever the
/// file says, and tmux's pass-through is the same limit), and never past the
/// data tick. no animation on screen: just the tick.
pub fn wait_for(flip: Option<Duration>, draw_cost: Duration, tick_left: Duration) -> Duration {
    match flip {
        Some(flip) => flip.max(draw_cost * 2).max(FRAME_CAP).min(tick_left),
        None => tick_left,
    }
}

/// may anything on the screen move right now? while nobody is typing: a key's echo must not queue behind a frame
/// of an emote or a name paint. a held emote keeps the frame it shows, a held paint the step it has. focus is no
/// part of it: a terminal cannot tell a window that is visible beside the one in front from one that is hidden,
/// and a chat on a second screen is for looking at.
pub fn moving_ok(typing: bool) -> bool {
    !typing
}

/// does an animation frame (an emote's flip or a paint's step, nothing else changed) get drawn now? only when
/// one is wanted and no key, paste or click is waiting: input is always read and answered first, so a frame of
/// motion never stands between a key and the screen.
pub fn animation_frame(wanted: bool, input_waiting: bool) -> bool {
    wanted && !input_waiting
}

/// synchronized output (DECSET 2026) holds presentation until a frame is whole,
/// so its blits land at once instead of tearing. wanted everywhere EXCEPT:
/// inside tmux with passthrough emotes (sixel/kitty), which tmux cannot see —
/// it repaints the whole pane when the frame ends, over every image just drawn;
/// and inside tmux on the console tier, where that same repaint rewrites every
/// reserved cell and the kernel blanks the emote pixels under them.
pub fn sync_wanted(tmux: bool, store_sync_ok: Option<bool>, console_tier: bool) -> bool {
    if !tmux {
        return true;
    }
    !console_tier && store_sync_ok.unwrap_or(true)
}

/// the start of a synchronized frame, written when the frame writes its first byte and not before.
const BEGIN_SYNC: &[u8] = b"\x1b[?2026h";

/// a frame's synchronized output (DECSET 2026) that is only opened if the frame writes something. a
/// frame with nothing to say (the screen is as it was) used to write the open, a cursor hide, a reset
/// and the close, every tick, for as long as the chat sat idle. `open` says a frame is starting; the
/// writers from [`SyncGate::out`] write the open ahead of their first byte; [`SyncGate::close`] writes
/// the close only if the open went out.
#[derive(Clone, Default)]
pub struct SyncGate {
    owed: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl SyncGate {
    /// a frame begins: its open is owed to the first byte written through a writer of this gate.
    pub fn open(&self) {
        self.owed.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// a writer whose first byte in a frame opens it.
    pub fn out<W: std::io::Write>(&self, w: W) -> FrameOut<W> {
        FrameOut {
            w,
            owed: self.owed.clone(),
        }
    }

    /// the frame ends: the close goes out only when the open did. an open never written is dropped, so
    /// whatever is written after it (pictures inside tmux go after the close) opens nothing.
    fn close<W: std::io::Write>(&self, out: &mut W) -> std::io::Result<()> {
        if self.owed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            Ok(())
        } else {
            crossterm::execute!(out, crossterm::terminal::EndSynchronizedUpdate)
        }
    }
}

/// see [`SyncGate`].
pub struct FrameOut<W: std::io::Write> {
    w: W,
    owed: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl<W: std::io::Write> std::io::Write for FrameOut<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if !buf.is_empty() && self.owed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.w.write_all(BEGIN_SYNC)?;
        }
        self.w.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.w.flush()
    }
}

/// the end of a frame: its pictures, and the close of its synchronized output when it has one.
/// a bare terminal gets the pictures inside, so they land with the text. inside tmux they go after
/// the close: for every picture tmux passes on it shows the outer terminal's cursor at its
/// top-left (tmux's tty_invalidate), and hides it again only once the pane is out of synchronized
/// output, so a picture inside left that cursor blinking in the corner while the frame was open.
pub fn close_frame<W: std::io::Write>(
    gate: &SyncGate,
    out: &mut W,
    sync: bool,
    tmux: bool,
    pictures: impl FnOnce(&mut W) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let close = |out: &mut W| if sync { gate.close(out) } else { Ok(()) };
    if tmux {
        close(out)?;
        return pictures(out);
    }
    // the close goes out even when a picture failed: a frame left open holds the terminal
    let drawn = pictures(out);
    close(out)?;
    drawn
}

#[derive(Default)]
pub struct ChatGate {
    last: Option<Instant>,
    key: Option<Instant>,
}

impl ChatGate {
    pub fn note_key(&mut self, now: Instant) {
        self.key = Some(now);
    }

    pub fn typing(&self, now: Instant) -> bool {
        self.key
            .is_some_and(|k| now.saturating_duration_since(k) < TYPING_HOLD)
    }

    pub fn gap(&self, now: Instant) -> Duration {
        if self.typing(now) {
            TYPING_GAP
        } else {
            CHAT_GAP
        }
    }

    /// may queued chat be applied (and so repainted) right now?
    pub fn due(&self, now: Instant) -> bool {
        self.last
            .is_none_or(|l| now.saturating_duration_since(l) >= self.gap(now))
    }

    /// chat was just applied.
    pub fn mark(&mut self, now: Instant) {
        self.last = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    #[test]
    fn a_swarm_of_animations_never_wakes_the_loop_faster_than_the_cap() {
        let tick = Duration::from_millis(200);
        let ms = Duration::from_millis;
        for flip in [0, 1, 5, 15] {
            let w = wait_for(Some(ms(flip)), Duration::ZERO, tick);
            assert!(w >= FRAME_CAP, "flip {flip}ms woke at {w:?}");
        }
        // a 20ms file (HYPER, 50fps) wakes at its own flip, not at the old 33ms cap
        assert_eq!(wait_for(Some(ms(20)), Duration::ZERO, tick), ms(20));
        assert_eq!(wait_for(Some(ms(20)), ms(5), tick), ms(20));
        // the terminal's own limit stays: a draw that costs 15ms holds it to 30, one that costs 40 to 80 (12fps)
        assert_eq!(wait_for(Some(ms(20)), ms(15), tick), ms(30));
        assert_eq!(wait_for(Some(ms(20)), ms(40), tick), ms(80));
        // a slow flip still waits its time, a slow draw still stretches it
        assert_eq!(wait_for(Some(ms(100)), Duration::ZERO, tick), ms(100));
        assert_eq!(wait_for(Some(ms(1)), ms(30), tick), ms(60));
        // the data tick is never overslept; nothing animating sleeps to the tick
        assert_eq!(wait_for(Some(ms(100)), Duration::ZERO, ms(40)), ms(40));
        assert_eq!(wait_for(None, Duration::ZERO, tick), tick);
    }

    /// the repaints a second a file gets, from the loop's own wait, at a given draw cost: HYPER is 20 frames of
    /// 20ms (50fps). every frame is shown only when the repaint lands on it, so the draws a second is the pace
    #[test]
    fn a_20ms_file_is_drawn_at_its_own_pace_and_a_slow_terminal_names_its_limit() {
        let ms = Duration::from_millis;
        let tick = ms(200);
        let fps = |cost: Duration| {
            let (mut t, mut draws) = (0u64, 0u32);
            let mut seen = Vec::new();
            while t < 2000 {
                let frame = (t / 20 % 20) as u8;
                seen.push(frame);
                draws += 1;
                let flip = ms(20 - t % 20);
                t += wait_for(Some(flip), cost, tick).as_millis() as u64;
            }
            let stepped = seen
                .windows(2)
                .filter(|w| (w[1] + 20 - w[0]) % 20 > 1)
                .count();
            (f64::from(draws) / 2.0, stepped)
        };
        let (free, stepped) = fps(Duration::ZERO);
        println!("a 20ms file: {free:.0} draws a second, {stepped} frames stepped over in 2s");
        assert!(free >= 48.0, "{free}");
        assert_eq!(stepped, 0);
        let (slow, _) = fps(ms(40));
        println!("a 20ms file on a terminal where a draw costs 40ms: {slow:.0} draws a second");
        assert!((11.0..=13.0).contains(&slow), "{slow}");
    }

    #[test]
    fn first_line_after_a_lull_is_immediate() {
        let t = Instant::now();
        let mut g = ChatGate::default();
        assert!(g.due(t));
        g.mark(t);
        assert!(g.due(at(t, 10_000)));
    }

    #[test]
    fn burst_is_coalesced_to_one_frame_per_gap() {
        let t = Instant::now();
        let mut g = ChatGate::default();
        g.mark(t);
        assert!(!g.due(at(t, 1)));
        assert!(!g.due(at(t, CHAT_GAP.as_millis() as u64 - 1)));
        assert!(g.due(at(t, CHAT_GAP.as_millis() as u64)));
    }

    #[test]
    fn typing_widens_the_gap_then_relaxes() {
        let t = Instant::now();
        let mut g = ChatGate::default();
        g.note_key(t);
        g.mark(t);
        assert!(g.typing(at(t, 100)));
        assert!(!g.due(at(t, CHAT_GAP.as_millis() as u64 + 1)));
        assert!(g.due(at(t, TYPING_GAP.as_millis() as u64)));
        let later = at(t, TYPING_HOLD.as_millis() as u64);
        assert!(!g.typing(later));
        assert_eq!(g.gap(later), CHAT_GAP);
    }

    #[test]
    fn keys_never_defer_themselves() {
        // input priority: due() only gates chat, so a key arriving mid-gap
        // changes the typing state but is never itself queued.
        let t = Instant::now();
        let mut g = ChatGate::default();
        g.mark(t);
        g.note_key(at(t, 5));
        assert!(!g.due(at(t, 6)));
        assert!(g.typing(at(t, 6)));
    }
}

#[cfg(test)]
mod sync_tests {
    use super::sync_wanted;

    #[test]
    fn the_console_tier_under_tmux_never_wraps_frames() {
        assert!(!sync_wanted(true, None, true));
    }

    #[test]
    fn everything_else_is_as_it_was() {
        // no tmux: always on, whatever the tier
        assert!(sync_wanted(false, None, true));
        assert!(sync_wanted(false, Some(false), false));
        // tmux + terminal graphics: only when tmux draws the sixel itself
        assert!(sync_wanted(true, Some(true), false));
        assert!(!sync_wanted(true, Some(false), false));
        // tmux, no graphics at all
        assert!(sync_wanted(true, None, false));
    }

    const CLOSE: &str = "\x1b[?2026l";
    const OPEN: &str = "\x1b[?2026h";

    /// one frame whose pictures write "PIC" (when `pic`), through a writer of the frame's gate.
    fn frame(sync: bool, tmux: bool, pic: bool, pictures: std::io::Result<()>) -> (String, bool) {
        use std::io::Write;
        let gate = super::SyncGate::default();
        let mut bytes = Vec::new();
        let mut out = gate.out(&mut bytes);
        if sync {
            gate.open();
        }
        let r = super::close_frame(&gate, &mut out, sync, tmux, |o| {
            if pic {
                o.write_all(b"PIC")?;
            }
            pictures
        });
        drop(out);
        (String::from_utf8(bytes).unwrap(), r.is_ok())
    }

    fn closed(sync: bool, tmux: bool, pictures: std::io::Result<()>) -> (String, bool) {
        frame(sync, tmux, true, pictures)
    }

    #[test]
    fn inside_tmux_the_pictures_go_after_the_close() {
        // tmux keeps the outer cursor shown at the top-left after each picture until the pane's
        // synchronized output ends: the close has to reach it first
        // the frame's text opened it (see `a_frame_opens_with_its_first_byte`); here the pictures are all
        // it holds, so the close drops the open and the pictures go out bare
        assert_eq!(closed(true, true, Ok(())), ("PIC".to_string(), true));
    }

    #[test]
    fn a_bare_terminal_gets_the_pictures_inside_the_frame() {
        assert_eq!(
            closed(true, false, Ok(())),
            (format!("{OPEN}PIC{CLOSE}"), true)
        );
    }

    #[test]
    fn no_synchronized_output_writes_no_close() {
        assert_eq!(closed(false, true, Ok(())), ("PIC".into(), true));
        assert_eq!(closed(false, false, Ok(())), ("PIC".into(), true));
    }

    #[test]
    fn a_failed_picture_still_closes_the_frame_and_says_so() {
        let e = || Err(std::io::Error::other("gone"));
        assert_eq!(
            closed(true, false, e()),
            (format!("{OPEN}PIC{CLOSE}"), false)
        );
        assert_eq!(closed(true, true, e()), ("PIC".to_string(), false));
    }

    #[test]
    fn a_frame_that_writes_nothing_writes_no_frame_at_all() {
        // the screen is as it was: no open, no close, whatever the terminal and tmux
        for tmux in [false, true] {
            assert_eq!(frame(true, tmux, false, Ok(())), (String::new(), true));
        }
    }

    #[test]
    fn a_frame_opens_with_its_first_byte() {
        use std::io::Write;
        let gate = super::SyncGate::default();
        let mut bytes = Vec::new();
        let mut text = gate.out(&mut bytes);
        gate.open();
        // an empty write, a flush: nothing to hold open yet
        text.write_all(b"").unwrap();
        text.flush().unwrap();
        text.write_all(b"cells").unwrap();
        text.write_all(b"more").unwrap();
        let mut end = Vec::new();
        super::close_frame(&gate, &mut end, true, false, |_| Ok(())).unwrap();
        drop(text);
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            format!("{OPEN}cellsmore")
        );
        assert_eq!(String::from_utf8(end).unwrap(), CLOSE);
    }

    #[test]
    fn a_frame_that_is_not_synchronized_never_opens() {
        assert_eq!(frame(false, false, true, Ok(())), ("PIC".to_string(), true));
    }
}
