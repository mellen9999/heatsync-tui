//! nothing this app says stays yellow by the box waiting for esc. what it says (a refusal, a reply, news) is
//! a dim row in the tab on screen, like every other line it voices, and scrolls away. the status line is
//! left to a question waiting for its key (`ask`: "press d again"), and to a list that draws its own footer.
//!
//! `settle` runs once per wake, before the frame: nothing on the key path.

use crate::app::{App, InputMode};

/// whether a question is still standing
type Stands = fn(&App) -> bool;

/// what the settle remembers between wakes
#[derive(Default)]
pub(crate) struct Said {
    /// the status line is this question (its words) and whether it still stands: it stays up until its answer
    /// comes or it falls (a key that is no answer, the window running out), and goes with it.
    asked: Option<(String, Stands)>,
    /// the words a list's footer already showed: seen there, so the row would only say it twice.
    seen: Option<String>,
}

impl App {
    /// a question the next key answers or cancels: it stays on the status line while `stands` says it does.
    pub(crate) fn ask(&mut self, text: String, stands: Stands) {
        self.said.asked = Some((text.clone(), stands));
        self.status = Some(text);
    }
}

/// the modes that draw the status line as part of their own footer (a list, a card, a search): what is
/// said there is read there, and leaving closes it.
fn footer_shows(mode: InputMode) -> bool {
    !matches!(
        mode,
        InputMode::Normal | InputMode::Insert | InputMode::Cursor
    )
}

/// move what the app said since the last wake off the status line: into the tab on screen as a note
/// row. true = something changed (draw).
pub(crate) fn settle(app: &mut App) -> bool {
    let Some(text) = app.status.clone() else {
        app.said.seen = None;
        app.said.asked = None;
        return false;
    };
    if let Some((words, stands)) = app.said.asked.clone() {
        if words == text {
            if stands(app) {
                return false;
            }
            // the question fell: its words go with it
            app.status = None;
            app.said.asked = None;
            return true;
        }
    }
    app.said.asked = None;
    if footer_shows(app.mode) {
        app.said.seen = Some(text);
        return false;
    }
    // no tab to say it in: the status line keeps it
    let Some(ch) = app.channels.get_mut(app.focus) else {
        return false;
    };
    let seen = app.said.seen.take().as_deref() == Some(text.as_str());
    app.status = None;
    if seen || text.trim().is_empty() {
        return true;
    }
    // the same words again right under themselves are not said twice
    let again = ch
        .messages
        .back()
        .is_some_and(|m| m.extra.local && m.note.as_ref().is_some_and(|n| n.what == text));
    if !again {
        ch.system(crate::feed::note_row(ch.platform, &text));
    }
    true
}

#[cfg(test)]
mod tests;
