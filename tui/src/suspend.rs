//! ctrl-z and a stop signal from another window: the screen is given back, the job stops where the shell
//! can see it, and `fg` takes the screen again. raw mode turns ctrl-z into a key, so the terminal never
//! stops us by itself; and a stop that came while the ui was up would freeze it on the alternate screen
//! with the shell's prompt written over it, then come back with the terminal cooked and no redraw.
//! there is no job to stop off unix, where ctrl-z does nothing as it always did.
//!
//! the same hand-over plays a video on the whole screen (`run_foreground`): a bare tty has no second pane.

/// the terminal is the shell's again: focus reports, paste mode and the mouse off, the console's colours
/// back, the screen restored. says whether the console had heatsync's colours (`take_back` sets them again).
#[cfg(unix)]
fn give_back() -> bool {
    let palette = crate::conpal::live();
    crate::alert::restore_terminal();
    let _ = ratatui::try_restore();
    palette
}

/// the terminal is ours again: raw mode, the alternate screen, reports, the console's colours if it had
/// them (a moment later: see `conpal::resume`), and the mouse if it was on.
#[cfg(unix)]
fn take_back(mouse: bool, palette: bool) {
    use std::io::Write;
    let _ = crossterm::terminal::enable_raw_mode();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::terminal::EnterAlternateScreen);
    crate::alert::enable_reports();
    if palette {
        crate::conpal::resume();
    }
    if mouse {
        let _ = std::io::stdout().write_all(crate::mouse::ON.as_bytes());
        let _ = std::io::stdout().flush();
    }
}

/// give the terminal back, stop until continued, take it again. the caller redraws everything after.
#[cfg(unix)]
pub fn now(mouse: bool) {
    let palette = give_back();
    unsafe {
        libc::signal(libc::SIGTSTP, libc::SIG_DFL);
        libc::raise(libc::SIGTSTP);
    }
    // continued (`fg`): the signal is ours again, the terminal is ours again
    crate::intr::stop_handler_on();
    take_back(mouse, palette);
}

#[cfg(not(unix))]
pub fn now(_mouse: bool) {}

/// run `cmd` on the whole screen: the terminal is given back, the program has it (and the keys) until it
/// ends, and it is taken again. ctrl-c is the program's while it runs (it is in the same group, so it
/// would reach the app too and end it after). `None` = the program could not start. the caller redraws.
#[cfg(all(unix, not(test)))]
pub fn run_foreground(
    mouse: bool,
    mut cmd: std::process::Command,
) -> Option<std::process::ExitStatus> {
    let palette = give_back();
    let old = unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) };
    // the program's own handlers are its own: ignored signals would be inherited, so it is put back at once
    let status = unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut cmd, || {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            Ok(())
        })
    }
    .status()
    .ok();
    unsafe { libc::signal(libc::SIGINT, old) };
    take_back(mouse, palette);
    status
}

#[cfg(all(not(unix), not(test)))]
pub fn run_foreground(
    _mouse: bool,
    _cmd: std::process::Command,
) -> Option<std::process::ExitStatus> {
    None
}
