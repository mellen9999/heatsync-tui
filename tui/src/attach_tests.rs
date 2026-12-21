//! the console look follows the terminal tmux is attached to NOW. the app starts on the linux console,
//! is detached, and is attached again from a terminal emulator (or the other way round): the same
//! running app has to draw what that terminal can show. blink is the console's bright background, and
//! in a terminal emulator it really blinks.

use crate::app::App;
use crate::draw::{emote_mode, settle_frame, ui};
use crate::tmuxenv::pretend_client;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;

/// a tab of striped lines, zebra on.
fn striped() -> App {
    let mut a = crate::special::tests::app();
    a.zebra = true;
    a.focus = 0;
    a.channels[0].messages.clear();
    for i in 0..6 {
        let mut m =
            crate::sendmark::stand_in(heatsync_core::Platform::Twitch, "xqc", "u", "hello", 1);
        m.extra.send = None;
        m.text = format!("line {i}");
        a.channels[0].record(m, 1);
    }
    a
}

/// one whole frame as the main loop draws it.
fn frame(a: &App) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(40, 10)).unwrap();
    t.draw(|f| {
        ui(f, a);
        settle_frame(f.buffer_mut(), emote_mode(a));
    })
    .unwrap();
    t.backend().buffer().clone()
}

fn blinks(b: &Buffer) -> usize {
    b.content
        .iter()
        .filter(|c| c.modifier.contains(Modifier::SLOW_BLINK))
        .count()
}

#[test]
fn a_client_on_a_tty_draws_the_console_stripe_and_one_moved_to_foot_draws_none_of_it() {
    let a = striped();
    let _on_the_tty = pretend_client("linux", "/dev/tty1");
    assert!(
        blinks(&frame(&a)) > 0,
        "the console shows its stripe as blink"
    );

    // the same running app, reattached from foot: nothing in the frame blinks, the stripe is a colour
    crate::layout::pretend_colorterm(true);
    let _in_foot = pretend_client("foot", "/dev/pts/4");
    let b = frame(&a);
    assert_eq!(blinks(&b), 0, "blink in foot is a flashing row");
    assert!(
        b.content
            .iter()
            .any(|c| c.bg == Color::Rgb(0x44, 0x44, 0x44)),
        "the stripe is #444444 in a truecolor terminal"
    );

    // and back to the tty
    let _back = pretend_client("linux", "/dev/tty2");
    assert!(blinks(&frame(&a)) > 0, "the console look is back");
}

#[test]
fn a_terminal_without_truecolor_gets_the_256_stripe_not_blink() {
    let a = striped();
    crate::layout::pretend_colorterm(false);
    let _in_foot = pretend_client("foot", "/dev/pts/4");
    let b = frame(&a);
    assert_eq!(blinks(&b), 0);
    assert!(b.content.iter().any(|c| c.bg == Color::Indexed(238)));
}

#[test]
fn a_client_that_is_a_terminal_first_and_a_tty_later_turns_the_console_look_on() {
    let a = striped();
    let _in_foot = pretend_client("foot", "/dev/pts/4");
    assert_eq!(blinks(&frame(&a)), 0);
    let _on_the_tty = pretend_client("linux", "/dev/tty1");
    assert!(blinks(&frame(&a)) > 0);
    // the console draws no 24-bit colour, whatever the variable says
    crate::layout::pretend_colorterm(true);
    assert!(
        frame(&a)
            .content
            .iter()
            .all(|c| !matches!(c.bg, Color::Rgb(..))),
        "{:?}",
        frame(&a)
            .content
            .iter()
            .find(|c| matches!(c.bg, Color::Rgb(..)))
    );
}

/// the picture tier on a pretend framebuffer: in foot the app draws names, not pixels for /dev/fb0.
#[cfg(target_os = "linux")]
#[test]
fn the_picture_tier_is_text_while_the_client_is_not_the_console() {
    use crate::emote::fb::FbEmotes;
    use crate::emote::fbdev::MemDev;
    use crate::emote::fbpack::{test_format, Format};
    use crate::layout::EmoteMode;
    use std::sync::Arc;
    let fmt = Format {
        xres: 40 * 8,
        yres: 10 * 16,
        line_len: 40 * 8 * 4,
        ..test_format(4)
    };
    let dev = Arc::new(MemDev::new(fmt.line_len * fmt.yres));
    let mut a = striped();
    a.fb = Some(FbEmotes::test(dev, fmt, 8, 16));
    let _on_the_tty = pretend_client("linux", "/dev/tty1");
    assert!(matches!(emote_mode(&a), EmoteMode::Fb(_)));
    let _in_foot = pretend_client("foot", "/dev/pts/4");
    assert!(matches!(emote_mode(&a), EmoteMode::Text));
    assert_eq!(blinks(&frame(&a)), 0);
    let _back = pretend_client("linux", "/dev/tty1");
    assert!(matches!(emote_mode(&a), EmoteMode::Fb(_)));
}
