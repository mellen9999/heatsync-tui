//! ctrl-z and a stop signal from another window: the screen is given back, the job stops where the shell
//! can see it, and `fg` takes the screen again. raw mode turns ctrl-z into a key, so the terminal never
//! stops us by itself; and a stop that came while the ui was up would freeze it on the alternate screen
//! with the shell's prompt written over it, then come back with the terminal cooked and no redraw.
//! there is no job to stop off unix, where ctrl-z does nothing as it always did.

/// give the terminal back, stop until continued, take it again. the caller redraws everything after.
#[cfg(unix)]
pub fn now(mouse: bool) {
    use std::io::Write;
    crate::alert::restore_terminal();
    let _ = ratatui::try_restore();
    unsafe {
        libc::signal(libc::SIGTSTP, libc::SIG_DFL);
        libc::raise(libc::SIGTSTP);
    }
    // continued (`fg`): the signal is ours again, the terminal is ours again
    crate::intr::stop_handler_on();
    let _ = crossterm::terminal::enable_raw_mode();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::terminal::EnterAlternateScreen);
    crate::alert::enable_reports();
    if mouse {
        let _ = std::io::stdout().write_all(crate::mouse::ON.as_bytes());
        let _ = std::io::stdout().flush();
    }
}

#[cfg(not(unix))]
pub fn now(_mouse: bool) {}
